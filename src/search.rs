//! OpusChess - Search Engine Module
//!
//! Single-threaded search built on top of the shared search core.

use std::collections::HashMap;

use crate::board::{Board, Move};
use crate::evaluation::static_exchange_eval;
use crate::move_generator::MoveGenerator;
use crate::search_core::{
    alphabeta, order_moves, score_from_tt, search_depth, SearchContext, SelectivityTrace,
    SelectivityTraceKind, TTData, ZobristHash, MAX_DEPTH,
};

pub use crate::search_core::{INFINITY, MATE_SCORE};

#[derive(Clone, Copy)]
struct TTEntry {
    hash_key: u64,
    data: TTData,
}

#[derive(Clone)]
pub struct TranspositionTable {
    table: HashMap<u64, TTEntry>,
    size: usize,
    mask: u64,
    pub hits: u64,
    pub writes: u64,
}

impl TranspositionTable {
    pub fn new(size_mb: usize) -> Self {
        let num_entries = (size_mb * 1024 * 1024) / 50;
        let mut size = 1usize;
        while size * 2 <= num_entries {
            size *= 2;
        }

        TranspositionTable {
            table: HashMap::with_capacity(size),
            size,
            mask: (size - 1) as u64,
            hits: 0,
            writes: 0,
        }
    }

    fn probe(&mut self, hash_key: u64) -> Option<TTData> {
        let entry = self.table.get(&(hash_key & self.mask)).copied();
        if let Some(entry) = entry {
            if entry.hash_key == hash_key {
                self.hits += 1;
                return Some(entry.data);
            }
        }
        None
    }

    fn store(&mut self, hash_key: u64, depth: i32, score: i32, flag: u8, best_move: Option<Move>) {
        let index = hash_key & self.mask;
        let should_replace = match self.table.get(&index) {
            None => true,
            Some(existing) => depth >= existing.data.depth || hash_key == existing.hash_key,
        };

        if should_replace {
            self.table.insert(index, TTEntry {
                hash_key,
                data: TTData { depth, score, flag, best_move },
            });
            self.writes += 1;
        }
    }

    pub fn clear(&mut self) {
        self.table.clear();
        self.hits = 0;
        self.writes = 0;
    }

    fn empty_like(&self) -> Self {
        TranspositionTable {
            table: HashMap::with_capacity(self.size),
            size: self.size,
            mask: self.mask,
            hits: 0,
            writes: 0,
        }
    }

    pub fn hashfull(&self) -> usize {
        if self.size == 0 {
            return 0;
        }
        ((self.writes as usize * 1000) / self.size).min(1000)
    }

    fn entry_for_hash(&self, hash_key: u64) -> Option<TTEntry> {
        self.table.get(&(hash_key & self.mask)).copied().filter(|entry| entry.hash_key == hash_key)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SearchDiagnostics {
    pub nodes: u64,
    pub tt_cutoffs: u64,
    pub null_move_cutoffs: u64,
    pub futility_prunes: u64,
    pub lmr_reductions: u64,
    pub lmr_researches: u64,
    pub quiescence_nodes: u64,
    pub quiescence_check_nodes: u64,
    pub quiescence_evasion_moves: u64,
    pub quiescence_capture_moves: u64,
    pub hashfull: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct RootMoveTrace {
    pub depth: i32,
    pub index: usize,
    pub mv: Move,
    pub score: i32,
    pub alpha_before: i32,
    pub beta: i32,
}

#[derive(Clone, Debug)]
pub struct RootMoveVerification {
    pub index: usize,
    pub mv: Move,
    pub score: i32,
    pub tt_depth: Option<i32>,
    pub tt_score: Option<i32>,
    pub tt_flag: Option<u8>,
    pub nodes: u64,
    pub tt_cutoffs: u64,
    pub null_move_cutoffs: u64,
    pub futility_prunes: u64,
    pub lmr_reductions: u64,
    pub lmr_researches: u64,
    pub hashfull: usize,
    pub pv: Vec<Move>,
}

#[derive(Clone, Debug)]
pub struct TTStoreTrace {
    pub label: String,
    pub hash_key: u64,
    pub depth: i32,
    pub score: i32,
    pub flag: u8,
    pub best_move: Option<Move>,
    pub ply: usize,
    pub is_root: bool,
    pub original_alpha: i32,
    pub final_alpha: i32,
    pub beta: i32,
}

pub struct SearchEngine {
    move_generator: MoveGenerator,
    pub nodes_searched: u64,
    pub best_move: Option<Move>,
    max_depth: i32,
    pub stop_search: bool,
    tt: TranspositionTable,
    zobrist: ZobristHash,
    killer_moves: [[Option<Move>; 2]; MAX_DEPTH],
    history: [[i32; 64]; 32],
    pub use_tt: bool,
    pub use_null_move: bool,
    pub use_lmr: bool,
    pub use_futility_pruning: bool,
    pub contempt: i32,
    tt_cutoffs: u64,
    null_move_cutoffs: u64,
    futility_prunes: u64,
    lmr_reductions: u64,
    lmr_researches: u64,
    pub collect_quiescence_diagnostics: bool,
    quiescence_nodes: u64,
    quiescence_check_nodes: u64,
    quiescence_evasion_moves: u64,
    quiescence_capture_moves: u64,
    pub pv: Vec<Move>,
    pub root_trace: Vec<RootMoveTrace>,
    pub tt_store_trace: Vec<TTStoreTrace>,
    pub selectivity_trace: Vec<SelectivityTrace>,
    pub selectivity_trace_limit: usize,
    pub selectivity_trace_min_depth: i32,
    pub selectivity_trace_min_ply: usize,
    pub selectivity_trace_kind: Option<SelectivityTraceKind>,
    tt_store_trace_targets: HashMap<u64, String>,
    search_start_time: std::time::Instant,
}

impl SearchEngine {
    pub fn new(tt_size_mb: usize) -> Self {
        SearchEngine {
            move_generator: MoveGenerator::new(),
            nodes_searched: 0,
            best_move: None,
            max_depth: 4,
            stop_search: false,
            tt: TranspositionTable::new(tt_size_mb),
            zobrist: ZobristHash::new(),
            killer_moves: [[None; 2]; MAX_DEPTH],
            history: [[0; 64]; 32],
            use_tt: true,
            use_null_move: true,
            use_lmr: true,
            use_futility_pruning: true,
            contempt: crate::search_core::CONTEMPT,
            tt_cutoffs: 0,
            null_move_cutoffs: 0,
            futility_prunes: 0,
            lmr_reductions: 0,
            lmr_researches: 0,
            collect_quiescence_diagnostics: false,
            quiescence_nodes: 0,
            quiescence_check_nodes: 0,
            quiescence_evasion_moves: 0,
            quiescence_capture_moves: 0,
            pv: Vec::new(),
            root_trace: Vec::new(),
            tt_store_trace: Vec::new(),
            selectivity_trace: Vec::new(),
            selectivity_trace_limit: 0,
            selectivity_trace_min_depth: 0,
            selectivity_trace_min_ply: 0,
            selectivity_trace_kind: None,
            tt_store_trace_targets: HashMap::new(),
            search_start_time: std::time::Instant::now(),
        }
    }

    pub fn search<F>(&mut self, board: &Board, depth: i32, mut info_callback: Option<F>) -> (Option<Move>, i32)
    where
        F: FnMut(i32, i32, u64, u64, &str, usize, u64),
    {
        self.nodes_searched = 0;
        self.best_move = None;
        self.max_depth = depth;
        self.stop_search = false;
        self.tt_cutoffs = 0;
        self.null_move_cutoffs = 0;
        self.futility_prunes = 0;
        self.lmr_reductions = 0;
        self.lmr_researches = 0;
        self.quiescence_nodes = 0;
        self.quiescence_check_nodes = 0;
        self.quiescence_evasion_moves = 0;
        self.quiescence_capture_moves = 0;
        self.pv.clear();
        self.root_trace.clear();
        self.tt_store_trace.clear();
        self.selectivity_trace.clear();
        self.search_start_time = std::time::Instant::now();
        self.killer_moves = [[None; 2]; MAX_DEPTH];

        let position_hash = self.zobrist.hash_position(board);
        let zobrist = self.zobrist.clone();
        let mut best_move = None;
        let mut best_score = -INFINITY;

        let score = search_depth(self, &zobrist, board, 1, position_hash, -INFINITY);
        if self.best_move.is_some() {
            best_move = self.best_move;
            best_score = score;
            self.extract_pv(board, position_hash, 1);
            if let Some(ref mut cb) = info_callback {
                self.report_info(1, score, cb);
            }
        }

        for current_depth in 2..=depth {
            if self.stop_search {
                break;
            }

            let score = search_depth(self, &zobrist, board, current_depth, position_hash, best_score);
            if !self.stop_search && self.best_move.is_some() {
                best_move = self.best_move;
                best_score = score;
                self.extract_pv(board, position_hash, current_depth);
                if let Some(ref mut cb) = info_callback {
                    self.report_info(current_depth, best_score, cb);
                }
            }
        }

        (best_move, best_score)
    }

    fn extract_pv(&mut self, board: &Board, position_hash: u64, depth: i32) {
        self.pv.clear();

        if !self.use_tt {
            if let Some(mv) = self.best_move {
                self.pv.push(mv);
            }
            return;
        }

        let mut seen_hashes = std::collections::HashSet::new();
        let mut current_hash = position_hash;
        let mut temp_board = board.clone();

        for _ in 0..depth.min(20) {
            if !seen_hashes.insert(current_hash) {
                break;
            }

            let entry = self.tt.entry_for_hash(current_hash);
            if let Some(entry) = entry {
                if let Some(mv) = entry.data.best_move {
                    self.pv.push(mv);
                    temp_board.make_move(&mv);
                    current_hash = self.zobrist.hash_position(&temp_board);
                } else {
                    break;
                }
            } else {
                break;
            }
        }
    }

    fn report_info<F>(&self, depth: i32, score: i32, callback: &mut F)
    where
        F: FnMut(i32, i32, u64, u64, &str, usize, u64),
    {
        let elapsed = self.search_start_time.elapsed();
        let time_ms = elapsed.as_millis() as u64;
        let nps = if time_ms > 0 { (self.nodes_searched * 1000) / time_ms } else { 0 };
        let hashfull = self.tt.hashfull();
        let pv_str = self.pv.iter().map(|m| m.to_uci()).collect::<Vec<_>>().join(" ");
        callback(depth, score, self.nodes_searched, time_ms, &pv_str, hashfull, nps);
    }

    pub fn stop(&mut self) {
        self.stop_search = true;
    }

    pub fn clear_tt(&mut self) {
        self.tt.clear();
    }

    pub fn diagnostics(&self) -> SearchDiagnostics {
        SearchDiagnostics {
            nodes: self.nodes_searched,
            tt_cutoffs: self.tt_cutoffs,
            null_move_cutoffs: self.null_move_cutoffs,
            futility_prunes: self.futility_prunes,
            lmr_reductions: self.lmr_reductions,
            lmr_researches: self.lmr_researches,
            quiescence_nodes: self.quiescence_nodes,
            quiescence_check_nodes: self.quiescence_check_nodes,
            quiescence_evasion_moves: self.quiescence_evasion_moves,
            quiescence_capture_moves: self.quiescence_capture_moves,
            hashfull: self.tt.hashfull(),
        }
    }

    pub fn diagnostic_root_tt_move(&self, board: &Board) -> Option<Move> {
        if !self.use_tt {
            return None;
        }

        let hash = self.zobrist.hash_position(board);
        self.tt.entry_for_hash(hash).and_then(|entry| entry.data.best_move)
    }

    pub fn diagnostic_root_tt_data(&self, board: &Board) -> Option<TTData> {
        if !self.use_tt {
            return None;
        }

        let hash = self.zobrist.hash_position(board);
        self.tt.entry_for_hash(hash).map(|entry| entry.data)
    }

    pub fn diagnostic_root_ordering(&self, board: &Board, limit: usize) -> Vec<Move> {
        let hash = self.zobrist.hash_position(board);
        let tt_move = if self.use_tt {
            self.tt.entry_for_hash(hash).and_then(|entry| entry.data.best_move)
        } else {
            None
        };
        let moves = self.move_generator.generate_legal_moves(board);
        let ordered = order_moves(self, board, moves, tt_move, 0);
        ordered.into_iter().take(limit).collect()
    }

    pub fn diagnostic_verify_root_moves(
        &self,
        board: &Board,
        depth: i32,
        limit: usize,
    ) -> Vec<RootMoveVerification> {
        self.diagnostic_verify_root_moves_with_state(board, depth, limit, true, true)
    }

    pub fn diagnostic_verify_root_moves_with_state(
        &self,
        board: &Board,
        depth: i32,
        limit: usize,
        inherit_tt: bool,
        inherit_history: bool,
    ) -> Vec<RootMoveVerification> {
        let root_order = self.diagnostic_root_ordering(board, limit);
        let child_depth = (depth - 1).max(0);

        root_order
            .into_iter()
            .enumerate()
            .map(|(index, mv)| {
                let mut verifier = self.diagnostic_state_snapshot(inherit_tt, inherit_history);
                let mut child_board = board.clone();
                child_board.make_move(&mv);

                let child_hash = verifier.zobrist.hash_position(&child_board);
                let child_tt = if verifier.use_tt {
                    verifier.tt.entry_for_hash(child_hash).map(|entry| entry.data)
                } else {
                    None
                };
                let zobrist = verifier.zobrist.clone();
                let mut temp_board = child_board.clone();
                let score = -alphabeta(
                    &mut verifier,
                    &zobrist,
                    &mut temp_board,
                    child_depth,
                    -INFINITY,
                    INFINITY,
                    1,
                    false,
                    child_hash,
                    true,
                );
                verifier.extract_pv(&child_board, child_hash, child_depth);
                let diagnostics = verifier.diagnostics();

                RootMoveVerification {
                    index,
                    mv,
                    score,
                    tt_depth: child_tt.map(|data| data.depth),
                    tt_score: child_tt.map(|data| score_from_tt(data.score, 1)),
                    tt_flag: child_tt.map(|data| data.flag),
                    nodes: diagnostics.nodes,
                    tt_cutoffs: diagnostics.tt_cutoffs,
                    null_move_cutoffs: diagnostics.null_move_cutoffs,
                    futility_prunes: diagnostics.futility_prunes,
                    lmr_reductions: diagnostics.lmr_reductions,
                    lmr_researches: diagnostics.lmr_researches,
                    hashfull: diagnostics.hashfull,
                    pv: verifier.pv,
                }
            })
            .collect()
    }

    pub fn diagnostic_trace_tt_stores(&mut self, targets: Vec<(String, u64)>) {
        self.tt_store_trace_targets = targets.into_iter().map(|(label, hash)| (hash, label)).collect();
        self.tt_store_trace.clear();
    }

    fn diagnostic_state_snapshot(&self, inherit_tt: bool, inherit_history: bool) -> Self {
        SearchEngine {
            move_generator: MoveGenerator::new(),
            nodes_searched: 0,
            best_move: None,
            max_depth: self.max_depth,
            stop_search: false,
            tt: if inherit_tt { self.tt.clone() } else { self.tt.empty_like() },
            zobrist: self.zobrist.clone(),
            killer_moves: if inherit_history { self.killer_moves } else { [[None; 2]; MAX_DEPTH] },
            history: if inherit_history { self.history } else { [[0; 64]; 32] },
            use_tt: self.use_tt,
            use_null_move: self.use_null_move,
            use_lmr: self.use_lmr,
            use_futility_pruning: self.use_futility_pruning,
            contempt: self.contempt,
            tt_cutoffs: 0,
            null_move_cutoffs: 0,
            futility_prunes: 0,
            lmr_reductions: 0,
            lmr_researches: 0,
            collect_quiescence_diagnostics: self.collect_quiescence_diagnostics,
            quiescence_nodes: 0,
            quiescence_check_nodes: 0,
            quiescence_evasion_moves: 0,
            quiescence_capture_moves: 0,
            pv: Vec::new(),
            root_trace: Vec::new(),
            tt_store_trace: Vec::new(),
            selectivity_trace: Vec::new(),
            selectivity_trace_limit: self.selectivity_trace_limit,
            selectivity_trace_min_depth: self.selectivity_trace_min_depth,
            selectivity_trace_min_ply: self.selectivity_trace_min_ply,
            selectivity_trace_kind: self.selectivity_trace_kind,
            tt_store_trace_targets: self.tt_store_trace_targets.clone(),
            search_start_time: std::time::Instant::now(),
        }
    }

    fn should_record_selectivity_trace(
        &self,
        kind: SelectivityTraceKind,
        ply: usize,
        depth: i32,
    ) -> bool {
        self.selectivity_trace.len() < self.selectivity_trace_limit
            && depth >= self.selectivity_trace_min_depth
            && ply >= self.selectivity_trace_min_ply
            && self.selectivity_trace_kind.map_or(true, |selected| selected == kind)
    }
}

impl SearchContext for SearchEngine {
    fn should_stop(&self) -> bool {
        self.stop_search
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

    fn use_futility_pruning(&self) -> bool {
        self.use_futility_pruning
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

    fn record_futility_prune_detail(
        &mut self,
        ply: usize,
        depth: i32,
        moves_searched: usize,
        mv: Move,
        static_eval: i32,
        alpha: i32,
    ) {
        if !self.should_record_selectivity_trace(SelectivityTraceKind::FutilityPrune, ply, depth) {
            return;
        }

        self.selectivity_trace.push(SelectivityTrace {
            kind: SelectivityTraceKind::FutilityPrune,
            ply,
            depth,
            moves_searched,
            mv,
            static_eval: Some(static_eval),
            alpha: Some(alpha),
            reduction: None,
            history_score: None,
            gives_check: false,
        });
    }

    fn record_lmr_reduction_detail(
        &mut self,
        ply: usize,
        depth: i32,
        moves_searched: usize,
        mv: Move,
        reduction: i32,
        history_score: i32,
        gives_check: bool,
    ) {
        if !self.should_record_selectivity_trace(SelectivityTraceKind::LmrReduction, ply, depth) {
            return;
        }

        self.selectivity_trace.push(SelectivityTrace {
            kind: SelectivityTraceKind::LmrReduction,
            ply,
            depth,
            moves_searched,
            mv,
            static_eval: None,
            alpha: None,
            reduction: Some(reduction),
            history_score: Some(history_score),
            gives_check,
        });
    }

    fn collect_quiescence_diagnostics(&self) -> bool {
        self.collect_quiescence_diagnostics
    }

    fn record_quiescence_node(&mut self, in_check: bool) {
        if !self.collect_quiescence_diagnostics {
            return;
        }

        self.quiescence_nodes += 1;
        if in_check {
            self.quiescence_check_nodes += 1;
        }
    }

    fn record_quiescence_moves(&mut self, in_check: bool, moves: usize) {
        if !self.collect_quiescence_diagnostics {
            return;
        }

        if in_check {
            self.quiescence_evasion_moves += moves as u64;
        } else {
            self.quiescence_capture_moves += moves as u64;
        }
    }

    fn record_tt_store(
        &mut self,
        hash_key: u64,
        depth: i32,
        score: i32,
        flag: u8,
        best_move: Option<Move>,
        ply: usize,
        is_root: bool,
        original_alpha: i32,
        final_alpha: i32,
        beta: i32,
    ) {
        if let Some(label) = self.tt_store_trace_targets.get(&hash_key) {
            self.tt_store_trace.push(TTStoreTrace {
                label: label.clone(),
                hash_key,
                depth,
                score,
                flag,
                best_move,
                ply,
                is_root,
                original_alpha,
                final_alpha,
                beta,
            });
        }
    }

    fn record_root_move_score(
        &mut self,
        depth: i32,
        index: usize,
        mv: Move,
        score: i32,
        alpha_before: i32,
        beta: i32,
    ) {
        self.root_trace.push(RootMoveTrace {
            depth,
            index,
            mv,
            score,
            alpha_before,
            beta,
        });
    }
}

impl Default for SearchEngine {
    fn default() -> Self {
        SearchEngine::new(64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectivity_trace_respects_limit() {
        let mut engine = SearchEngine::new(1);
        engine.selectivity_trace_limit = 1;
        engine.selectivity_trace_min_depth = 3;
        engine.selectivity_trace_min_ply = 3;

        <SearchEngine as SearchContext>::record_futility_prune_detail(
            &mut engine,
            2,
            2,
            4,
            Move::new(0, 1),
            -500,
            -100,
        );
        <SearchEngine as SearchContext>::record_lmr_reduction_detail(
            &mut engine,
            3,
            4,
            5,
            Move::new(1, 2),
            1,
            0,
            false,
        );

        assert_eq!(engine.selectivity_trace.len(), 1);
        assert_eq!(engine.selectivity_trace[0].kind, SelectivityTraceKind::LmrReduction);
        assert_eq!(engine.selectivity_trace[0].mv.to_uci(), "b1c1");
    }
}
