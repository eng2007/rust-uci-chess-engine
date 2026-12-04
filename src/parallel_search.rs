//! OpusChess - Parallel Search Module (Lazy SMP)

use std::cmp::Reverse;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}};
use std::thread;
use std::time::Instant;

use crate::board::{Board, Move};
use crate::evaluation::static_exchange_eval;
use crate::move_generator::MoveGenerator;
use crate::search::{RootMoveTrace, SearchEngine};
use crate::search_core::{order_moves, search_depth, SearchContext, TTData, ZobristHash, INFINITY, MAX_DEPTH};

#[derive(Clone, Copy)]
struct SharedTTEntry {
    hash_key: u64,
    data: TTData,
    generation: u16,
}

const TT_SHARDS: usize = 64;

struct SharedTTShard<const BUCKET_SIZE: usize> {
    entries: Vec<[Option<SharedTTEntry>; BUCKET_SIZE]>,
    mask: usize,
}

impl<const BUCKET_SIZE: usize> SharedTTShard<BUCKET_SIZE> {
    fn new(size: usize) -> Self {
        SharedTTShard {
            entries: vec![[None; BUCKET_SIZE]; size],
            mask: size - 1,
        }
    }

    #[inline]
    fn slot_index(&self, bucket_index: u64) -> usize {
        (bucket_index as usize) & self.mask
    }

    fn probe(&mut self, bucket_index: u64, hash_key: u64, current_generation: u16) -> Option<TTData> {
        let slot_index = self.slot_index(bucket_index);
        self.entries[slot_index]
            .iter_mut()
            .flatten()
            .find(|entry| entry.hash_key == hash_key)
            .map(|entry| {
                entry.generation = current_generation;
                entry.data
            })
    }

    fn store(
        &mut self,
        bucket_index: u64,
        hash_key: u64,
        depth: i32,
        score: i32,
        flag: u8,
        best_move: Option<Move>,
        current_generation: u16,
    ) -> bool {
        let slot_index = self.slot_index(bucket_index);
        let bucket = &mut self.entries[slot_index];
        let new_entry = SharedTTEntry {
            hash_key,
            data: TTData { depth, score, flag, best_move },
            generation: current_generation,
        };

        for entry in bucket.iter_mut() {
            match entry {
                Some(existing) if existing.hash_key == hash_key => {
                    let existing_age = generation_age(current_generation, existing.generation);
                    if depth > existing.data.depth || (depth == existing.data.depth && existing_age > 0) {
                        *entry = Some(new_entry);
                        return true;
                    } else {
                        existing.generation = current_generation;
                        return false;
                    }
                }
                None => {
                    *entry = Some(new_entry);
                    return true;
                }
                _ => {}
            }
        }

        let replace_index = bucket.iter()
            .enumerate()
            .max_by_key(|(_, entry)| {
                entry
                    .map(|e| (generation_age(current_generation, e.generation), Reverse(e.data.depth)))
                    .unwrap_or((u16::MAX, Reverse(i32::MIN)))
            })
            .map(|(index, _)| index)
            .unwrap_or(0);

        bucket[replace_index] = Some(new_entry);
        true
    }

    fn clear(&mut self) {
        self.entries.fill([None; BUCKET_SIZE]);
    }
}

pub struct SharedTranspositionTable<const BUCKET_SIZE: usize> {
    shards: Vec<Mutex<SharedTTShard<BUCKET_SIZE>>>,
    size: usize,
    mask: u64,
    hits: AtomicU64,
    writes: AtomicU64,
    current_generation: AtomicU64,
}

impl<const BUCKET_SIZE: usize> SharedTranspositionTable<BUCKET_SIZE> {
    pub fn new(size_mb: usize) -> Self {
        let num_entries = (size_mb * 1024 * 1024) / 50;
        let mut size = 1usize;
        while size * 2 <= num_entries {
            size *= 2;
        }
        let shard_capacity = (size / TT_SHARDS.max(1)).max(1).next_power_of_two();
        let mut shards = Vec::with_capacity(TT_SHARDS);
        for _ in 0..TT_SHARDS {
            shards.push(Mutex::new(SharedTTShard::new(shard_capacity)));
        }

        SharedTranspositionTable {
            shards,
            size,
            mask: (size - 1) as u64,
            hits: AtomicU64::new(0),
            writes: AtomicU64::new(0),
            current_generation: AtomicU64::new(0),
        }
    }

    fn generation(&self) -> u16 {
        self.current_generation.load(Ordering::Relaxed) as u16
    }

    pub fn advance_generation(&self) -> u16 {
        self.current_generation.fetch_add(1, Ordering::Relaxed).wrapping_add(1) as u16
    }

    #[inline]
    fn bucket_index(&self, hash_key: u64) -> u64 {
        hash_key & self.mask
    }

    #[inline]
    fn shard_index(&self, bucket_index: u64) -> usize {
        (bucket_index as usize) & (TT_SHARDS - 1)
    }

    fn probe(&self, hash_key: u64) -> Option<TTData> {
        let bucket_index = self.bucket_index(hash_key);
        let shard_index = self.shard_index(bucket_index);
        let current_generation = self.generation();
        let mut shard = self.shards[shard_index].lock().unwrap();
        let entry = shard.probe(bucket_index, hash_key, current_generation);
        if entry.is_some() {
            self.hits.fetch_add(1, Ordering::Relaxed);
        }
        entry
    }

    fn store(&self, hash_key: u64, depth: i32, score: i32, flag: u8, best_move: Option<Move>) {
        let bucket_index = self.bucket_index(hash_key);
        let shard_index = self.shard_index(bucket_index);
        let current_generation = self.generation();
        let mut shard = self.shards[shard_index].lock().unwrap();
        if shard.store(bucket_index, hash_key, depth, score, flag, best_move, current_generation) {
            self.writes.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn clear(&self) {
        for shard in &self.shards {
            shard.lock().unwrap().clear();
        }
        self.hits.store(0, Ordering::Relaxed);
        self.writes.store(0, Ordering::Relaxed);
        self.current_generation.store(0, Ordering::Relaxed);
    }

    pub fn hashfull(&self) -> usize {
        if self.size == 0 {
            return 0;
        }
        ((self.writes.load(Ordering::Relaxed) as usize * 1000) / self.size).min(1000)
    }
}

#[inline]
fn generation_age(current_generation: u16, entry_generation: u16) -> u16 {
    current_generation.wrapping_sub(entry_generation)
}

struct WorkerSearch<const BUCKET_SIZE: usize> {
    move_generator: MoveGenerator,
    zobrist: ZobristHash,
    nodes_searched: u64,
    best_move: Option<Move>,
    stop_search: Arc<AtomicBool>,
    tt: Arc<SharedTranspositionTable<BUCKET_SIZE>>,
    killer_moves: [[Option<Move>; 2]; MAX_DEPTH],
    history: [[i32; 64]; 32],
    use_tt: bool,
    use_null_move: bool,
    use_lmr: bool,
    contempt: i32,
    thread_id: usize,
    root_trace: Vec<RootMoveTrace>,
    tt_cutoffs: u64,
    null_move_cutoffs: u64,
    futility_prunes: u64,
    lmr_reductions: u64,
    lmr_researches: u64,
}

impl<const BUCKET_SIZE: usize> WorkerSearch<BUCKET_SIZE> {
    fn new(
        thread_id: usize,
        stop_search: Arc<AtomicBool>,
        tt: Arc<SharedTranspositionTable<BUCKET_SIZE>>,
        use_tt: bool,
        use_null_move: bool,
        use_lmr: bool,
        contempt: i32,
    ) -> Self {
        WorkerSearch {
            move_generator: MoveGenerator::new(),
            zobrist: ZobristHash::new(),
            nodes_searched: 0,
            best_move: None,
            stop_search,
            tt,
            killer_moves: [[None; 2]; MAX_DEPTH],
            history: [[0; 64]; 32],
            use_tt,
            use_null_move,
            use_lmr,
            contempt,
            thread_id,
            root_trace: Vec::new(),
            tt_cutoffs: 0,
            null_move_cutoffs: 0,
            futility_prunes: 0,
            lmr_reductions: 0,
            lmr_researches: 0,
        }
    }

    fn search(&mut self, board: &Board, depth: i32) -> (Option<Move>, i32) {
        self.nodes_searched = 0;
        self.best_move = None;
        self.root_trace.clear();
        self.tt_cutoffs = 0;
        self.null_move_cutoffs = 0;
        self.futility_prunes = 0;
        self.lmr_reductions = 0;
        self.lmr_researches = 0;
        self.killer_moves = [[None; 2]; MAX_DEPTH];

        let position_hash = self.zobrist.hash_position(board);
        let zobrist = self.zobrist.clone();
        let mut best_move = None;
        let mut best_score = -INFINITY;
        let thread_depth_offset = if self.thread_id % 2 == 1 { 1 } else { 0 };

        let score = search_depth(self, &zobrist, board, 1, position_hash, -INFINITY);
        if self.best_move.is_some() {
            best_move = self.best_move;
            best_score = score;
        }

        for current_depth in 2..=depth {
            if self.stop_search.load(Ordering::Relaxed) {
                break;
            }

            let effective_depth = current_depth + thread_depth_offset;
            let score = search_depth(self, &zobrist, board, effective_depth, position_hash, best_score);
            if !self.stop_search.load(Ordering::Relaxed) && self.best_move.is_some() {
                best_move = self.best_move;
                best_score = score;
            }
        }

        (best_move, best_score)
    }

    fn root_ordering(&self, board: &Board, limit: usize) -> Vec<Move> {
        let position_hash = self.zobrist.hash_position(board);
        let tt_move = if self.use_tt {
            self.tt.probe(position_hash).and_then(|entry| entry.best_move)
        } else {
            None
        };
        let moves = self.move_generator.generate_legal_moves(board);
        order_moves(self, board, moves, tt_move, 0)
            .into_iter()
            .take(limit)
            .collect()
    }
}

impl<const BUCKET_SIZE: usize> SearchContext for WorkerSearch<BUCKET_SIZE> {
    fn should_stop(&self) -> bool {
        self.stop_search.load(Ordering::Relaxed)
    }

    fn increment_nodes(&mut self) {
        self.nodes_searched += 1;
    }

    fn generate_legal_moves(&self, board: &Board) -> Vec<Move> {
        self.move_generator.generate_legal_moves(board)
    }

    fn has_legal_move(&self, board: &Board) -> bool {
        self.move_generator.has_legal_move(board)
    }

    fn generate_legal_tactical_moves(&self, board: &Board) -> Vec<Move> {
        self.move_generator.generate_legal_tactical_moves(board)
    }

    fn generate_pseudo_legal_tactical_moves(&self, board: &Board) -> Vec<Move> {
        self.move_generator.generate_pseudo_legal_tactical_moves(board)
    }

    fn is_legal_after_move(&self, board: &Board) -> bool {
        self.move_generator.is_legal_after_move(board)
    }

    fn is_in_check(&self, board: &Board) -> bool {
        self.move_generator.is_in_check(board)
    }

    fn tt_probe(&mut self, hash_key: u64) -> Option<TTData> {
        if self.use_tt {
            self.tt.probe(hash_key)
        } else {
            None
        }
    }

    fn tt_store(&mut self, hash_key: u64, depth: i32, score: i32, flag: u8, best_move: Option<Move>) {
        self.tt.store(hash_key, depth, score, flag, best_move);
    }

    fn use_tt(&self) -> bool {
        self.use_tt
    }

    fn use_null_move(&self) -> bool {
        self.use_null_move
    }

    fn use_lmr(&self) -> bool {
        self.use_lmr
    }

    fn contempt(&self) -> i32 {
        self.contempt
    }

    fn killer_move(&self, ply: usize, slot: usize) -> Option<Move> {
        self.killer_moves[ply][slot]
    }

    fn set_killer_move(&mut self, ply: usize, slot: usize, mv: Option<Move>) {
        self.killer_moves[ply][slot] = mv;
    }

    fn history_score(&self, piece: usize, to_sq: usize) -> i32 {
        self.history[piece][to_sq]
    }

    fn add_history(&mut self, piece: usize, to_sq: usize, delta: i32) {
        self.history[piece][to_sq] += delta;
    }

    fn set_root_best_move(&mut self, mv: Move) {
        self.best_move = Some(mv);
    }

    fn see(&self, board: &Board, mv: &Move) -> i32 {
        static_exchange_eval(board, mv, &self.move_generator)
    }

    fn root_move_offset(&self) -> usize {
        self.thread_id
    }

    fn record_root_move_score(
        &mut self,
        _depth: i32,
        _index: usize,
        _mv: Move,
        score: i32,
        _alpha_before: i32,
        _beta: i32,
    ) {
        if self.thread_id == 0 {
            self.root_trace.push(RootMoveTrace {
                depth: _depth,
                index: _index,
                mv: _mv,
                score,
                alpha_before: _alpha_before,
                beta: _beta,
            });
        }
    }

    fn record_tt_cutoff(&mut self) {
        self.tt_cutoffs += 1;
    }

    fn record_null_cutoff(&mut self) {
        self.null_move_cutoffs += 1;
    }

    fn record_futility_prune(&mut self) {
        self.futility_prunes += 1;
    }

    fn record_lmr_reduction(&mut self) {
        self.lmr_reductions += 1;
    }

    fn record_lmr_research(&mut self) {
        self.lmr_researches += 1;
    }
}

pub struct ParallelSearchResult {
    pub best_move: Option<Move>,
    pub score: i32,
    pub nodes: u64,
}

pub struct GenericParallelSearchEngine<const BUCKET_SIZE: usize> {
    pub num_threads: usize,
    tt_size_mb: usize,
    tt: Arc<SharedTranspositionTable<BUCKET_SIZE>>,
    stop_search: Arc<AtomicBool>,
    pub use_tt: bool,
    pub use_null_move: bool,
    pub use_lmr: bool,
    pub contempt: i32,
    pub root_id_rerank: bool,
    pub root_id_rerank_moves: usize,
    pub root_id_rerank_margin: i32,
    pub root_id_rerank_min_depth: i32,
    pub nodes_searched: u64,
    pub tt_cutoffs: u64,
    pub null_move_cutoffs: u64,
    pub futility_prunes: u64,
    pub lmr_reductions: u64,
    pub lmr_researches: u64,
    pub best_move: Option<Move>,
    pub pv: Vec<Move>,
    pub root_trace: Vec<RootMoveTrace>,
    search_start_time: Instant,
}

pub type TwoWayParallelSearchEngine = GenericParallelSearchEngine<2>;
pub type FourWayParallelSearchEngine = GenericParallelSearchEngine<4>;
pub type ParallelSearchEngine = TwoWayParallelSearchEngine;

impl<const BUCKET_SIZE: usize> GenericParallelSearchEngine<BUCKET_SIZE> {
    pub fn new(tt_size_mb: usize, num_threads: usize) -> Self {
        let threads = if num_threads == 0 { num_cpus::get() } else { num_threads };
        GenericParallelSearchEngine {
            num_threads: threads.max(1),
            tt_size_mb,
            tt: Arc::new(SharedTranspositionTable::new(tt_size_mb)),
            stop_search: Arc::new(AtomicBool::new(false)),
            use_tt: true,
            use_null_move: true,
            use_lmr: true,
            contempt: crate::search_core::CONTEMPT,
            root_id_rerank: false,
            root_id_rerank_moves: 4,
            root_id_rerank_margin: 20,
            root_id_rerank_min_depth: 6,
            nodes_searched: 0,
            tt_cutoffs: 0,
            null_move_cutoffs: 0,
            futility_prunes: 0,
            lmr_reductions: 0,
            lmr_researches: 0,
            best_move: None,
            pv: Vec::new(),
            root_trace: Vec::new(),
            search_start_time: Instant::now(),
        }
    }

    pub fn search<F>(&mut self, board: &Board, depth: i32, mut info_callback: Option<F>) -> (Option<Move>, i32)
    where
        F: FnMut(i32, i32, u64, u64, &str, usize, u64),
    {
        self.stop_search.store(false, Ordering::SeqCst);
        self.tt.advance_generation();
        self.nodes_searched = 0;
        self.tt_cutoffs = 0;
        self.null_move_cutoffs = 0;
        self.futility_prunes = 0;
        self.lmr_reductions = 0;
        self.lmr_researches = 0;
        self.best_move = None;
        self.pv.clear();
        self.root_trace.clear();
        self.search_start_time = Instant::now();

        let tt = Arc::clone(&self.tt);
        let stop = Arc::clone(&self.stop_search);
        let use_tt = self.use_tt;
        let use_null_move = self.use_null_move;
        let use_lmr = self.use_lmr;
        let contempt = self.contempt;
        let num_threads = self.num_threads;

        let board_clone = board.clone();
        let helper_handles: Vec<_> = (1..num_threads).map(|thread_id| {
            let board = board_clone.clone();
            let tt = Arc::clone(&tt);
            let stop = Arc::clone(&stop);
            thread::spawn(move || {
                let mut worker = WorkerSearch::new(thread_id, stop, tt, use_tt, use_null_move, use_lmr, contempt);
                let result = worker.search(&board, depth);
                (
                    result.0,
                    result.1,
                    worker.nodes_searched,
                    worker.tt_cutoffs,
                    worker.null_move_cutoffs,
                    worker.futility_prunes,
                    worker.lmr_reductions,
                    worker.lmr_researches,
                )
            })
        }).collect();

        let mut main_worker = WorkerSearch::new(0, Arc::clone(&stop), Arc::clone(&tt), use_tt, use_null_move, use_lmr, contempt);
        let position_hash = main_worker.zobrist.hash_position(board);
        let zobrist = main_worker.zobrist.clone();
        let mut best_move = None;
        let mut best_score = -INFINITY;

        let score = search_depth(&mut main_worker, &zobrist, board, 1, position_hash, -INFINITY);
        if main_worker.best_move.is_some() {
            best_move = main_worker.best_move;
            best_score = score;
            self.extract_pv(board, best_move, 1);

            if let Some(ref mut cb) = info_callback {
                self.report_info(1, score, main_worker.nodes_searched, cb);
            }
        }

        for current_depth in 2..=depth {
            if self.stop_search.load(Ordering::Relaxed) {
                break;
            }

            let score = search_depth(&mut main_worker, &zobrist, board, current_depth, position_hash, best_score);
            if !self.stop_search.load(Ordering::Relaxed) && main_worker.best_move.is_some() {
                best_move = main_worker.best_move;
                best_score = score;
                self.extract_pv(board, best_move, current_depth);

                if let Some(ref mut cb) = info_callback {
                    self.report_info(current_depth, best_score, main_worker.nodes_searched, cb);
                }
            }
        }

        let search_completed = !self.stop_search.load(Ordering::Relaxed);
        self.stop_search.store(true, Ordering::SeqCst);
        let root_trace = main_worker.root_trace.clone();
        let mut post_search_adjusted = false;

        let mut total_nodes = main_worker.nodes_searched;
        let mut total_tt_cutoffs = main_worker.tt_cutoffs;
        let mut total_null_move_cutoffs = main_worker.null_move_cutoffs;
        let mut total_futility_prunes = main_worker.futility_prunes;
        let mut total_lmr_reductions = main_worker.lmr_reductions;
        let mut total_lmr_researches = main_worker.lmr_researches;
        for handle in helper_handles {
            if let Ok((
                mv,
                score,
                nodes,
                tt_cutoffs,
                null_move_cutoffs,
                futility_prunes,
                lmr_reductions,
                lmr_researches,
            )) = handle.join() {
                total_nodes += nodes;
                total_tt_cutoffs += tt_cutoffs;
                total_null_move_cutoffs += null_move_cutoffs;
                total_futility_prunes += futility_prunes;
                total_lmr_reductions += lmr_reductions;
                total_lmr_researches += lmr_researches;
                if score > best_score && mv.is_some() {
                    best_move = mv;
                    best_score = score;
                }
            }
        }

        if search_completed {
            if let Some((reranked_move, reranked_score, rerank_nodes)) =
                self.maybe_rerank_root_with_child_id(board, depth, &main_worker)
            {
                total_nodes += rerank_nodes;
                best_move = Some(reranked_move);
                best_score = reranked_score;
                post_search_adjusted = true;
            }

        }

        self.nodes_searched = total_nodes;
        self.tt_cutoffs = total_tt_cutoffs;
        self.null_move_cutoffs = total_null_move_cutoffs;
        self.futility_prunes = total_futility_prunes;
        self.lmr_reductions = total_lmr_reductions;
        self.lmr_researches = total_lmr_researches;
        self.best_move = best_move;
        self.extract_pv(board, best_move, depth);
        self.root_trace = root_trace;

        if post_search_adjusted {
            if let Some(ref mut cb) = info_callback {
                self.report_info(depth, best_score, self.nodes_searched, cb);
            }
        }

        (best_move, best_score)
    }

    fn maybe_rerank_root_with_child_id(
        &self,
        board: &Board,
        depth: i32,
        main_worker: &WorkerSearch<BUCKET_SIZE>,
    ) -> Option<(Move, i32, u64)> {
        if !self.root_id_rerank || depth < self.root_id_rerank_min_depth {
            return None;
        }

        let mut scores = main_worker
            .root_trace
            .iter()
            .filter_map(|trace| (trace.depth == depth).then_some(trace.score))
            .collect::<Vec<_>>();
        scores.sort_by(|a, b| b.cmp(a));
        scores.dedup();
        let margin = match scores.as_slice() {
            [best, second, ..] => best - second,
            [_best] => 0,
            [] => return None,
        };

        if margin > self.root_id_rerank_margin {
            return None;
        }

        let limit = self.root_id_rerank_moves.max(1);
        let root_moves = main_worker.root_ordering(board, limit);
        if root_moves.is_empty() {
            return None;
        }

        let child_depth = (depth - 1).max(0);
        let mut reranked_move = None;
        let mut reranked_score = -INFINITY;
        let mut rerank_nodes = 0u64;

        for mv in root_moves {
            let mut child_board = board.clone();
            child_board.make_move(&mv);

            let mut child_engine = SearchEngine::new(self.tt_size_mb);
            child_engine.use_tt = self.use_tt;
            child_engine.use_null_move = self.use_null_move;
            child_engine.use_lmr = self.use_lmr;
            child_engine.contempt = self.contempt;

            let (_child_best, child_score) =
                child_engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&child_board, child_depth, None);
            let root_score = -child_score;
            rerank_nodes += child_engine.diagnostics().nodes;

            if root_score > reranked_score {
                reranked_score = root_score;
                reranked_move = Some(mv);
            }
        }

        reranked_move.map(|mv| (mv, reranked_score, rerank_nodes))
    }

    fn extract_pv(&mut self, board: &Board, root_move: Option<Move>, depth: i32) {
        self.pv.clear();

        let Some(root_move) = root_move else {
            return;
        };

        self.pv.push(root_move);
        if !self.use_tt || depth <= 1 {
            return;
        }

        let mut seen_hashes = std::collections::HashSet::new();
        let mut temp_board = board.clone();
        temp_board.make_move(&root_move);
        let mut current_hash = ZobristHash::new().hash_position(&temp_board);

        for _ in 1..depth.min(20) {
            if !seen_hashes.insert(current_hash) {
                break;
            }

            let Some(entry) = self.tt.probe(current_hash) else {
                break;
            };

            let Some(mv) = entry.best_move else {
                break;
            };

            self.pv.push(mv);
            temp_board.make_move(&mv);
            current_hash = ZobristHash::new().hash_position(&temp_board);
        }
    }

    fn report_info<F>(&self, depth: i32, score: i32, nodes: u64, callback: &mut F)
    where
        F: FnMut(i32, i32, u64, u64, &str, usize, u64),
    {
        let elapsed = self.search_start_time.elapsed();
        let time_ms = elapsed.as_millis() as u64;
        let nps = if time_ms > 0 { (nodes * 1000) / time_ms } else { 0 };
        let hashfull = self.tt.hashfull();
        let pv_str = self.pv.iter().map(|m| m.to_uci()).collect::<Vec<_>>().join(" ");
        callback(depth, score, nodes, time_ms, &pv_str, hashfull, nps);
    }

    pub fn stop(&self) {
        self.stop_search.store(true, Ordering::SeqCst);
    }

    pub fn stop_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop_search)
    }

    pub fn clear_tt(&self) {
        self.tt.clear();
    }

    pub fn hashfull(&self) -> usize {
        self.tt.hashfull()
    }

    pub fn set_threads(&mut self, threads: usize) {
        self.num_threads = if threads == 0 { num_cpus::get() } else { threads.max(1) };
    }

    pub fn fork_for_search(&self) -> Self {
        GenericParallelSearchEngine {
            num_threads: self.num_threads,
            tt_size_mb: self.tt_size_mb,
            tt: Arc::clone(&self.tt),
            stop_search: Arc::new(AtomicBool::new(false)),
            use_tt: self.use_tt,
            use_null_move: self.use_null_move,
            use_lmr: self.use_lmr,
            contempt: self.contempt,
            root_id_rerank: self.root_id_rerank,
            root_id_rerank_moves: self.root_id_rerank_moves,
            root_id_rerank_margin: self.root_id_rerank_margin,
            root_id_rerank_min_depth: self.root_id_rerank_min_depth,
            nodes_searched: 0,
            tt_cutoffs: 0,
            null_move_cutoffs: 0,
            futility_prunes: 0,
            lmr_reductions: 0,
            lmr_researches: 0,
            best_move: None,
            pv: Vec::new(),
            root_trace: Vec::new(),
            search_start_time: Instant::now(),
        }
    }
}

impl<const BUCKET_SIZE: usize> Default for GenericParallelSearchEngine<BUCKET_SIZE> {
    fn default() -> Self {
        GenericParallelSearchEngine::new(64, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search_core::{TT_ALPHA, TT_EXACT};

    #[test]
    fn two_way_bucket_keeps_two_colliding_entries() {
        let mut shard = SharedTTShard::<2>::new(1);
        let bucket_index = 0u64;

        shard.store(bucket_index, 0x10, 4, 100, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x20, 6, 200, TT_ALPHA, None, 1);

        assert_eq!(shard.probe(bucket_index, 0x10, 1).unwrap().score, 100);
        assert_eq!(shard.probe(bucket_index, 0x20, 1).unwrap().score, 200);
    }

    #[test]
    fn two_way_bucket_replaces_shallowest_entry_on_overflow() {
        let mut shard = SharedTTShard::<2>::new(1);
        let bucket_index = 0u64;

        shard.store(bucket_index, 0x10, 2, 100, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x20, 6, 200, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x30, 4, 300, TT_EXACT, None, 1);

        assert!(shard.probe(bucket_index, 0x10, 1).is_none());
        assert_eq!(shard.probe(bucket_index, 0x20, 1).unwrap().score, 200);
        assert_eq!(shard.probe(bucket_index, 0x30, 1).unwrap().score, 300);
    }

    #[test]
    fn two_way_bucket_does_not_replace_deeper_entry_with_shallower_same_hash() {
        let mut shard = SharedTTShard::<2>::new(1);
        let bucket_index = 0u64;

        shard.store(bucket_index, 0x10, 8, 500, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x10, 4, 100, TT_ALPHA, None, 1);

        let entry = shard.probe(bucket_index, 0x10, 1).unwrap();
        assert_eq!(entry.depth, 8);
        assert_eq!(entry.score, 500);
        assert_eq!(entry.flag, TT_EXACT);
    }

    #[test]
    fn aging_prefers_replacing_old_entries_before_fresh_ones() {
        let mut shard = SharedTTShard::<2>::new(1);
        let bucket_index = 0u64;

        shard.store(bucket_index, 0x10, 6, 100, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x20, 4, 200, TT_EXACT, None, 2);
        shard.store(bucket_index, 0x30, 3, 300, TT_EXACT, None, 3);

        assert!(shard.probe(bucket_index, 0x10, 3).is_none());
        assert_eq!(shard.probe(bucket_index, 0x20, 3).unwrap().score, 200);
        assert_eq!(shard.probe(bucket_index, 0x30, 3).unwrap().score, 300);
    }

    #[test]
    fn probe_refreshes_generation_and_protects_recent_hit() {
        let mut shard = SharedTTShard::<2>::new(1);
        let bucket_index = 0u64;

        shard.store(bucket_index, 0x10, 4, 100, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x20, 6, 200, TT_EXACT, None, 2);
        assert_eq!(shard.probe(bucket_index, 0x10, 3).unwrap().score, 100);
        shard.store(bucket_index, 0x30, 5, 300, TT_EXACT, None, 3);

        assert_eq!(shard.probe(bucket_index, 0x10, 3).unwrap().score, 100);
        assert!(shard.probe(bucket_index, 0x20, 3).is_none());
        assert_eq!(shard.probe(bucket_index, 0x30, 3).unwrap().score, 300);
    }

    #[test]
    fn four_way_bucket_keeps_more_colliding_entries() {
        let mut shard = SharedTTShard::<4>::new(1);
        let bucket_index = 0u64;

        shard.store(bucket_index, 0x10, 2, 100, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x20, 3, 200, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x30, 4, 300, TT_EXACT, None, 1);
        shard.store(bucket_index, 0x40, 5, 400, TT_EXACT, None, 1);

        assert_eq!(shard.probe(bucket_index, 0x10, 1).unwrap().score, 100);
        assert_eq!(shard.probe(bucket_index, 0x20, 1).unwrap().score, 200);
        assert_eq!(shard.probe(bucket_index, 0x30, 1).unwrap().score, 300);
        assert_eq!(shard.probe(bucket_index, 0x40, 1).unwrap().score, 400);
    }

    #[test]
    fn parallel_search_records_main_worker_root_trace() {
        let board = Board::new();
        let mut engine = TwoWayParallelSearchEngine::new(1, 1);

        let (best_move, _) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, 2, None);

        assert!(best_move.is_some());
        assert!(!engine.root_trace.is_empty());
        assert!(engine
            .root_trace
            .iter()
            .any(|trace| trace.depth == 2 && trace.index == 0));
    }
}
