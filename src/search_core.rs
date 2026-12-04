use crate::board::{Board, Move};
use crate::evaluation::{evaluate, evaluate_move, PIECE_VALUES};
use crate::types::*;
use rand::prelude::*;

pub const INFINITY: i32 = 100000;
pub const MATE_SCORE: i32 = 50000;
pub const MAX_DEPTH: usize = 100;
pub const MATE_SCORE_THRESHOLD: i32 = MATE_SCORE - MAX_DEPTH as i32;
pub const TT_EXACT: u8 = 0;
pub const TT_ALPHA: u8 = 1;
pub const TT_BETA: u8 = 2;
pub const NULL_MOVE_REDUCTION: i32 = 2;
pub const LMR_FULL_DEPTH_MOVES: usize = 4;
pub const LMR_REDUCTION_LIMIT: i32 = 3;
pub const ASPIRATION_WINDOW: i32 = 50;
pub const FUTILITY_MARGIN: [i32; 4] = [0, 200, 300, 500];
pub const CHECK_EXTENSION: i32 = 1;
pub const CONTEMPT: i32 = 25;
pub const NULL_MOVE_STATIC_EVAL_MARGIN: i32 = 0;
pub const LMR_HISTORY_KEEP_FULL_DEPTH: i32 = 3_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectivityTraceKind {
    FutilityPrune,
    LmrReduction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectivityTrace {
    pub kind: SelectivityTraceKind,
    pub ply: usize,
    pub depth: i32,
    pub moves_searched: usize,
    pub mv: Move,
    pub static_eval: Option<i32>,
    pub alpha: Option<i32>,
    pub reduction: Option<i32>,
    pub history_score: Option<i32>,
    pub gives_check: bool,
}

#[derive(Clone)]
pub struct ZobristHash {
    piece_keys: [[u64; 64]; 32],
    pub side_key: u64,
    castling_keys: [u64; 16],
    ep_keys: [u64; 9],
}

impl ZobristHash {
    pub fn new() -> Self {
        let mut rng = StdRng::seed_from_u64(12345);

        let mut piece_keys = [[0u64; 64]; 32];
        for piece in 0..32 {
            for sq in 0..64 {
                piece_keys[piece][sq] = rng.gen();
            }
        }

        let side_key = rng.gen();

        let mut castling_keys = [0u64; 16];
        for i in 0..16 {
            castling_keys[i] = rng.gen();
        }

        let mut ep_keys = [0u64; 9];
        for i in 0..9 {
            ep_keys[i] = rng.gen();
        }

        ZobristHash { piece_keys, side_key, castling_keys, ep_keys }
    }

    pub fn hash_position(&self, board: &Board) -> u64 {
        let mut h = 0u64;

        for sq in 0..64 {
            let piece = board.squares[sq];
            if piece != EMPTY {
                h ^= self.piece_keys[piece as usize][sq];
            }
        }

        if !board.white_to_move {
            h ^= self.side_key;
        }

        h ^= self.castling_keys[board.castling_rights as usize];

        let ep_idx = if board.en_passant_square >= 0 {
            (board.en_passant_square as usize) % 8
        } else {
            8
        };
        h ^= self.ep_keys[ep_idx];

        h
    }

    pub fn hash_after_null_move(&self, position_hash: u64, old_en_passant_square: i8) -> u64 {
        let old_ep_idx = if old_en_passant_square >= 0 {
            (old_en_passant_square as usize) % 8
        } else {
            8
        };

        position_hash ^ self.side_key ^ self.ep_keys[old_ep_idx] ^ self.ep_keys[8]
    }
}

impl Default for ZobristHash {
    fn default() -> Self {
        ZobristHash::new()
    }
}

#[derive(Clone, Copy)]
pub struct TTData {
    pub depth: i32,
    pub score: i32,
    pub flag: u8,
    pub best_move: Option<Move>,
}

pub trait SearchContext {
    fn should_stop(&self) -> bool;
    fn increment_nodes(&mut self);
    fn generate_legal_moves(&self, board: &Board) -> Vec<Move>;
    fn has_legal_move(&self, board: &Board) -> bool {
        !self.generate_legal_moves(board).is_empty()
    }
    fn generate_legal_tactical_moves(&self, board: &Board) -> Vec<Move> {
        self.generate_legal_moves(board)
            .into_iter()
            .filter(|m| board.squares[m.to_sq] != EMPTY || m.is_en_passant || m.promotion != 0)
            .collect()
    }
    fn generate_pseudo_legal_tactical_moves(&self, board: &Board) -> Vec<Move> {
        self.generate_legal_tactical_moves(board)
    }
    fn is_legal_after_move(&self, _board: &Board) -> bool { true }
    fn is_in_check(&self, board: &Board) -> bool;
    fn tt_probe(&mut self, hash_key: u64) -> Option<TTData>;
    fn tt_store(&mut self, hash_key: u64, depth: i32, score: i32, flag: u8, best_move: Option<Move>);
    fn use_tt(&self) -> bool;
    fn use_null_move(&self) -> bool;
    fn use_lmr(&self) -> bool;
    fn use_futility_pruning(&self) -> bool { true }
    fn contempt(&self) -> i32 { CONTEMPT }
    fn killer_move(&self, ply: usize, slot: usize) -> Option<Move>;
    fn set_killer_move(&mut self, ply: usize, slot: usize, mv: Option<Move>);
    fn history_score(&self, piece: usize, to_sq: usize) -> i32;
    fn add_history(&mut self, piece: usize, to_sq: usize, delta: i32);
    fn set_root_best_move(&mut self, mv: Move);
    fn see(&self, board: &Board, mv: &Move) -> i32;
    fn root_move_offset(&self) -> usize { 0 }
    fn record_tt_cutoff(&mut self) {}
    fn record_null_cutoff(&mut self) {}
    fn record_futility_prune(&mut self) {}
    fn record_lmr_reduction(&mut self) {}
    fn record_lmr_research(&mut self) {}
    fn record_futility_prune_detail(
        &mut self,
        _ply: usize,
        _depth: i32,
        _moves_searched: usize,
        _mv: Move,
        _static_eval: i32,
        _alpha: i32,
    ) {
    }
    fn record_lmr_reduction_detail(
        &mut self,
        _ply: usize,
        _depth: i32,
        _moves_searched: usize,
        _mv: Move,
        _reduction: i32,
        _history_score: i32,
        _gives_check: bool,
    ) {
    }
    fn collect_quiescence_diagnostics(&self) -> bool { false }
    fn record_quiescence_node(&mut self, _in_check: bool) {}
    fn record_quiescence_moves(&mut self, _in_check: bool, _moves: usize) {}
    fn record_tt_store(
        &mut self,
        _hash_key: u64,
        _depth: i32,
        _score: i32,
        _flag: u8,
        _best_move: Option<Move>,
        _ply: usize,
        _is_root: bool,
        _original_alpha: i32,
        _final_alpha: i32,
        _beta: i32,
    ) {}
    fn record_root_move_score(
        &mut self,
        _depth: i32,
        _index: usize,
        _mv: Move,
        _score: i32,
        _alpha_before: i32,
        _beta: i32,
    ) {}
}

pub fn draw_score(contempt: i32) -> i32 {
    -contempt.abs()
}

#[inline]
pub fn score_to_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_SCORE_THRESHOLD {
        score + ply as i32
    } else if score <= -MATE_SCORE_THRESHOLD {
        score - ply as i32
    } else {
        score
    }
}

#[inline]
pub fn score_from_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_SCORE_THRESHOLD {
        score - ply as i32
    } else if score <= -MATE_SCORE_THRESHOLD {
        score + ply as i32
    } else {
        score
    }
}

#[inline]
pub fn apply_mate_distance_pruning(mut alpha: i32, mut beta: i32, ply: usize) -> Option<(i32, i32)> {
    let mate_alpha = -MATE_SCORE + ply as i32;
    let mate_beta = MATE_SCORE - ply as i32 - 1;

    if alpha < mate_alpha {
        alpha = mate_alpha;
    }
    if beta > mate_beta {
        beta = mate_beta;
    }

    if alpha >= beta {
        None
    } else {
        Some((alpha, beta))
    }
}

#[inline]
pub fn widen_aspiration_window(alpha: i32, beta: i32, score: i32, delta: i32) -> (i32, i32, i32) {
    let next_delta = (delta * 2).min(INFINITY / 2);

    if score <= alpha {
        ((alpha - delta).max(-INFINITY), beta, next_delta)
    } else if score >= beta {
        (alpha, (beta + delta).min(INFINITY), next_delta)
    } else {
        (alpha, beta, delta)
    }
}

#[inline]
pub fn diversify_root_moves(mut moves: Vec<Move>, offset: usize, tt_move: Option<Move>) -> Vec<Move> {
    if moves.len() <= 1 || offset == 0 {
        return moves;
    }

    let start_index = if tt_move.is_some() && moves.first().copied() == tt_move {
        1
    } else {
        0
    };

    if moves.len() - start_index <= 1 {
        return moves;
    }

    let rotate_by = offset % (moves.len() - start_index);
    moves[start_index..].rotate_left(rotate_by);
    moves
}

pub fn search_depth<C: SearchContext>(
    ctx: &mut C,
    zobrist: &ZobristHash,
    board: &Board,
    depth: i32,
    position_hash: u64,
    previous_score: i32,
) -> i32 {
    if depth <= 1 || previous_score <= -INFINITY / 2 {
        let mut temp_board = board.clone();
        return alphabeta(ctx, zobrist, &mut temp_board, depth, -INFINITY, INFINITY, 0, true, position_hash, true);
    }

    let mut alpha = previous_score - ASPIRATION_WINDOW;
    let mut beta = previous_score + ASPIRATION_WINDOW;
    let mut delta = ASPIRATION_WINDOW;

    loop {
        let mut temp_board = board.clone();
        let score = alphabeta(ctx, zobrist, &mut temp_board, depth, alpha, beta, 0, true, position_hash, true);

        if ctx.should_stop() {
            return score;
        }

        if score <= alpha {
            let (_, widened_beta, widened_delta) = widen_aspiration_window(alpha, beta, score, delta);
            alpha = -INFINITY;
            beta = widened_beta;
            delta = widened_delta;
        } else if score >= beta {
            (alpha, beta, delta) = widen_aspiration_window(alpha, beta, score, delta);
        } else {
            return score;
        }
    }
}

pub fn alphabeta<C: SearchContext>(
    ctx: &mut C,
    zobrist: &ZobristHash,
    board: &mut Board,
    depth: i32,
    mut alpha: i32,
    mut beta: i32,
    ply: usize,
    is_root: bool,
    position_hash: u64,
    allow_null: bool,
) -> i32 {
    if ctx.should_stop() {
        return 0;
    }

    ctx.increment_nodes();
    let original_alpha = alpha;

    if !is_root {
        if board.is_fifty_moves() || board.is_repetition() {
            return draw_score(ctx.contempt());
        }
        if board.has_insufficient_material() {
            return draw_score(ctx.contempt());
        }

        if let Some((new_alpha, new_beta)) = apply_mate_distance_pruning(alpha, beta, ply) {
            alpha = new_alpha;
            beta = new_beta;
        } else {
            return alpha;
        }
    }

    let mut tt_move = None;
    if ctx.use_tt() {
        if let Some(entry) = ctx.tt_probe(position_hash) {
            let entry_score = score_from_tt(entry.score, ply);
            if !is_root && entry.depth >= depth {
                match entry.flag {
                    TT_EXACT => {
                        ctx.record_tt_cutoff();
                        return entry_score;
                    }
                    TT_ALPHA if entry_score <= alpha => {
                        ctx.record_tt_cutoff();
                        return alpha;
                    }
                    TT_BETA if entry_score >= beta => {
                        ctx.record_tt_cutoff();
                        return beta;
                    }
                    _ => {}
                }
            }
            tt_move = entry.best_move;
        }
    }

    let in_check = ctx.is_in_check(board);
    let extended_depth = if in_check { depth + CHECK_EXTENSION } else { depth };

    if extended_depth <= 0 {
        if !ctx.has_legal_move(board) {
            return if in_check { -MATE_SCORE + ply as i32 } else { 0 };
        }
        return quiescence(ctx, zobrist, board, alpha, beta);
    }

    let moves = ctx.generate_legal_moves(board);

    if moves.is_empty() {
        return if in_check { -MATE_SCORE + ply as i32 } else { 0 };
    }

    let static_eval = if extended_depth <= 4 && !in_check && alpha.abs() < MATE_SCORE - 100 {
        Some(evaluate(board))
    } else {
        None
    };

    let can_try_null_move = should_try_null_move(
        ctx.use_null_move(),
        allow_null,
        is_root,
        in_check,
        extended_depth,
        has_big_pieces(board),
        beta,
        static_eval.unwrap_or_else(|| evaluate(board)),
    );
    if can_try_null_move {
        let old_ep = board.en_passant_square;
        board.white_to_move = !board.white_to_move;
        board.en_passant_square = -1;
        let null_hash = zobrist.hash_after_null_move(position_hash, old_ep);

        let null_score = -alphabeta(
            ctx,
            zobrist,
            board,
            extended_depth - 1 - NULL_MOVE_REDUCTION,
            -beta,
            -beta + 1,
            ply + 1,
            false,
            null_hash,
            false,
        );

        board.white_to_move = !board.white_to_move;
        board.en_passant_square = old_ep;

        if null_score >= beta {
            ctx.record_null_cutoff();
            return beta;
        }
    }

    let mut ordered_moves = order_moves(ctx, board, moves, tt_move, ply);
    if is_root {
        ordered_moves = diversify_root_moves(ordered_moves, ctx.root_move_offset(), tt_move);
    }
    let mut best_score = -INFINITY;
    let mut best_move_at_node = None;
    let mut moves_searched = 0;

    for mv in ordered_moves {
        if ctx.should_stop() {
            break;
        }

        let is_capture = board.squares[mv.to_sq] != EMPTY || mv.is_en_passant;
        let is_quiet = !is_capture && mv.promotion == 0;

        if let Some(se) = static_eval {
            if should_apply_futility_prune(
                ctx.use_futility_pruning(),
                moves_searched,
                extended_depth,
                in_check,
                is_quiet,
                se,
                alpha,
            ) {
                ctx.record_futility_prune();
                ctx.record_futility_prune_detail(ply, extended_depth, moves_searched, mv, se, alpha);
                moves_searched += 1;
                continue;
            }
        }

        let undo = board.make_move(&mv);
        let new_hash = zobrist.hash_position(board);
        let gives_check = ctx.is_in_check(board);
        let piece = undo.moved_piece as usize;
        let history_score = if piece < 32 {
            ctx.history_score(piece, mv.to_sq)
        } else {
            0
        };
        let is_killer = ply < MAX_DEPTH
            && (Some(mv) == ctx.killer_move(ply, 0) || Some(mv) == ctx.killer_move(ply, 1));

        let score = if should_reduce_late_move(
            ctx.use_lmr(),
            extended_depth,
            moves_searched,
            is_quiet,
            in_check,
            gives_check,
            is_killer,
            history_score,
        ) {
            let reduction = 1 + (moves_searched as i32 / 6);
            ctx.record_lmr_reduction();
            ctx.record_lmr_reduction_detail(
                ply,
                extended_depth,
                moves_searched,
                mv,
                reduction,
                history_score,
                gives_check,
            );
            let reduced_depth = (extended_depth - 1 - reduction).max(1);

            let mut lmr_score = -alphabeta(
                ctx,
                zobrist,
                board,
                reduced_depth,
                -alpha - 1,
                -alpha,
                ply + 1,
                false,
                new_hash,
                true,
            );

            if lmr_score > alpha {
                ctx.record_lmr_research();
                lmr_score = -alphabeta(
                    ctx,
                    zobrist,
                    board,
                    extended_depth - 1,
                    -beta,
                    -alpha,
                    ply + 1,
                    false,
                    new_hash,
                    true,
                );
            }
            lmr_score
        } else if moves_searched > 0 {
            let mut pvs_score = -alphabeta(
                ctx,
                zobrist,
                board,
                extended_depth - 1,
                -alpha - 1,
                -alpha,
                ply + 1,
                false,
                new_hash,
                true,
            );

            if pvs_score > alpha && pvs_score < beta {
                pvs_score = -alphabeta(
                    ctx,
                    zobrist,
                    board,
                    extended_depth - 1,
                    -beta,
                    -alpha,
                    ply + 1,
                    false,
                    new_hash,
                    true,
                );
            }
            pvs_score
        } else {
            -alphabeta(
                ctx,
                zobrist,
                board,
                extended_depth - 1,
                -beta,
                -alpha,
                ply + 1,
                false,
                new_hash,
                true,
            )
        };

        board.unmake_move(&mv, &undo);

        if is_root {
            ctx.record_root_move_score(extended_depth, moves_searched, mv, score, alpha, beta);
        }

        if score > best_score {
            best_score = score;
            best_move_at_node = Some(mv);
            if is_root {
                ctx.set_root_best_move(mv);
            }
        }

        if score > alpha {
            alpha = score;
        }

        if alpha >= beta {
            if is_quiet && ply < MAX_DEPTH {
                ctx.set_killer_move(ply, 1, ctx.killer_move(ply, 0));
                ctx.set_killer_move(ply, 0, Some(mv));
                ctx.add_history(piece, mv.to_sq, extended_depth * extended_depth);
            }
            break;
        }

        moves_searched += 1;
    }

    if ctx.use_tt() && !ctx.should_stop() {
        let flag = if best_score <= original_alpha {
            TT_ALPHA
        } else if best_score >= beta {
            TT_BETA
        } else {
            TT_EXACT
        };
        ctx.record_tt_store(
            position_hash,
            extended_depth,
            best_score,
            flag,
            best_move_at_node,
            ply,
            is_root,
            original_alpha,
            alpha,
            beta,
        );
        ctx.tt_store(
            position_hash,
            extended_depth,
            score_to_tt(best_score, ply),
            flag,
            best_move_at_node,
        );
    }

    best_score
}

pub fn quiescence<C: SearchContext>(
    ctx: &mut C,
    zobrist: &ZobristHash,
    board: &mut Board,
    mut alpha: i32,
    beta: i32,
) -> i32 {
    let _ = zobrist;
    ctx.increment_nodes();

    let in_check = ctx.is_in_check(board);
    let collect_quiescence_diagnostics = ctx.collect_quiescence_diagnostics();
    if collect_quiescence_diagnostics {
        ctx.record_quiescence_node(in_check);
    }
    if !in_check {
        let stand_pat = evaluate(board);
        if stand_pat >= beta {
            return beta;
        }
        if stand_pat > alpha {
            alpha = stand_pat;
        }
    }

    let mut tactical_moves = if in_check {
        let moves = ctx.generate_legal_moves(board);
        if collect_quiescence_diagnostics {
            ctx.record_quiescence_moves(true, moves.len());
        }
        if moves.is_empty() {
            return -MATE_SCORE;
        }
        moves
    } else {
        let moves = ctx.generate_pseudo_legal_tactical_moves(board);
        if collect_quiescence_diagnostics {
            ctx.record_quiescence_moves(false, moves.len());
        }
        moves
    };
    tactical_moves.sort_by_key(|m| -evaluate_move(board, m));

    for mv in tactical_moves {
        if ctx.should_stop() {
            break;
        }

        let undo = board.make_move(&mv);
        if !in_check && !ctx.is_legal_after_move(board) {
            board.unmake_move(&mv, &undo);
            continue;
        }

        let score = -quiescence(ctx, zobrist, board, -beta, -alpha);
        board.unmake_move(&mv, &undo);

        if score >= beta {
            return beta;
        }
        if score > alpha {
            alpha = score;
        }
    }

    alpha
}

pub fn order_moves<C: SearchContext>(
    ctx: &C,
    board: &Board,
    moves: Vec<Move>,
    tt_move: Option<Move>,
    ply: usize,
) -> Vec<Move> {
    let mut scored_moves: Vec<(Move, i32)> = moves.into_iter().map(|m| {
        let mut score = 0i32;

        if Some(m) == tt_move {
            score += 10_000_000;
        }

        let victim = board.squares[m.to_sq];
        if victim != EMPTY || m.is_en_passant {
            let see_score = ctx.see(board, &m);
            if see_score >= 0 {
                score += 1_000_000 + see_score;
            } else {
                score += 100_000 + see_score;
            }
        }

        if m.promotion != 0 {
            score += 900_000 + PIECE_VALUES[m.promotion as usize];
        }

        if ply < MAX_DEPTH {
            if Some(m) == ctx.killer_move(ply, 0) {
                score += 800_000;
            } else if Some(m) == ctx.killer_move(ply, 1) {
                score += 700_000;
            }
        }

        let piece = board.squares[m.from_sq] as usize;
        if piece < 32 {
            score += ctx.history_score(piece, m.to_sq);
        }

        (m, score)
    }).collect();

    scored_moves.sort_by(|a, b| b.1.cmp(&a.1));
    scored_moves.into_iter().map(|(m, _)| m).collect()
}

pub fn has_big_pieces(board: &Board) -> bool {
    let color = if board.white_to_move { WHITE } else { BLACK };

    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece != EMPTY && get_piece_color(piece) == color {
            let pt = get_piece_type(piece);
            if pt == KNIGHT || pt == BISHOP || pt == ROOK || pt == QUEEN {
                return true;
            }
        }
    }
    false
}

#[inline]
pub fn should_try_null_move(
    use_null_move: bool,
    allow_null: bool,
    is_root: bool,
    in_check: bool,
    depth: i32,
    has_big_piece: bool,
    beta: i32,
    static_eval: i32,
) -> bool {
    use_null_move
        && allow_null
        && !is_root
        && !in_check
        && depth >= 3
        && has_big_piece
        && beta.abs() < MATE_SCORE_THRESHOLD
        && static_eval >= beta - NULL_MOVE_STATIC_EVAL_MARGIN
}

#[inline]
pub fn should_reduce_late_move(
    use_lmr: bool,
    depth: i32,
    moves_searched: usize,
    is_quiet: bool,
    in_check: bool,
    gives_check: bool,
    is_killer: bool,
    history_score: i32,
) -> bool {
    use_lmr
        && moves_searched >= LMR_FULL_DEPTH_MOVES
        && depth >= LMR_REDUCTION_LIMIT
        && is_quiet
        && !in_check
        && !gives_check
        && !is_killer
        && history_score < LMR_HISTORY_KEEP_FULL_DEPTH
}

#[inline]
pub fn should_apply_futility_prune(
    use_futility_pruning: bool,
    moves_searched: usize,
    depth: i32,
    in_check: bool,
    is_quiet: bool,
    static_eval: i32,
    alpha: i32,
) -> bool {
    if !use_futility_pruning
        || moves_searched == 0
        || !(1..=3).contains(&depth)
        || in_check
        || !is_quiet
    {
        return false;
    }

    static_eval + FUTILITY_MARGIN[depth as usize] <= alpha
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluation::static_exchange_eval;
    use crate::move_generator::MoveGenerator;

    struct TestSearchContext {
        move_generator: MoveGenerator,
        nodes: u64,
        quiescence_nodes: u64,
        quiescence_check_nodes: u64,
        quiescence_evasion_moves: u64,
        quiescence_capture_moves: u64,
    }

    impl TestSearchContext {
        fn new() -> Self {
            Self {
                move_generator: MoveGenerator::new(),
                nodes: 0,
                quiescence_nodes: 0,
                quiescence_check_nodes: 0,
                quiescence_evasion_moves: 0,
                quiescence_capture_moves: 0,
            }
        }
    }

    impl SearchContext for TestSearchContext {
        fn should_stop(&self) -> bool {
            false
        }

        fn increment_nodes(&mut self) {
            self.nodes += 1;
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

        fn tt_probe(&mut self, _hash_key: u64) -> Option<TTData> {
            None
        }

        fn tt_store(&mut self, _hash_key: u64, _depth: i32, _score: i32, _flag: u8, _best_move: Option<Move>) {}

        fn use_tt(&self) -> bool {
            false
        }

        fn use_null_move(&self) -> bool {
            false
        }

        fn use_lmr(&self) -> bool {
            false
        }

        fn killer_move(&self, _ply: usize, _slot: usize) -> Option<Move> {
            None
        }

        fn set_killer_move(&mut self, _ply: usize, _slot: usize, _mv: Option<Move>) {}

        fn history_score(&self, _piece: usize, _to_sq: usize) -> i32 {
            0
        }

        fn add_history(&mut self, _piece: usize, _to_sq: usize, _delta: i32) {}

        fn set_root_best_move(&mut self, _mv: Move) {}

        fn collect_quiescence_diagnostics(&self) -> bool {
            true
        }

        fn record_quiescence_node(&mut self, in_check: bool) {
            self.quiescence_nodes += 1;
            if in_check {
                self.quiescence_check_nodes += 1;
            }
        }

        fn record_quiescence_moves(&mut self, in_check: bool, moves: usize) {
            if in_check {
                self.quiescence_evasion_moves += moves as u64;
            } else {
                self.quiescence_capture_moves += moves as u64;
            }
        }

        fn see(&self, board: &Board, mv: &Move) -> i32 {
            static_exchange_eval(board, mv, &self.move_generator)
        }
    }

    #[test]
    fn mate_scores_round_trip_at_same_ply() {
        let positive = MATE_SCORE - 7;
        let negative = -MATE_SCORE + 9;

        assert_eq!(score_from_tt(score_to_tt(positive, 5), 5), positive);
        assert_eq!(score_from_tt(score_to_tt(negative, 6), 6), negative);
    }

    #[test]
    fn mate_scores_adjust_for_different_probe_ply() {
        let winning_score = MATE_SCORE - 5;
        let losing_score = -MATE_SCORE + 5;
        let stored_winning = score_to_tt(winning_score, 4);
        let stored_losing = score_to_tt(losing_score, 4);

        assert_eq!(score_from_tt(stored_winning, 2), MATE_SCORE - 3);
        assert_eq!(score_from_tt(stored_losing, 2), -MATE_SCORE + 3);
    }

    #[test]
    fn horizon_terminal_detection_matches_legal_move_existence() {
        let zobrist = ZobristHash::new();
        let mut ctx = TestSearchContext::new();
        let mut stalemate = Board::from_fen("7k/5Q2/7K/8/8/8/8/8 b - - 0 1").expect("stalemate FEN");
        let mut mate = Board::from_fen("7k/6Q1/6K1/8/8/8/8/8 b - - 0 1").expect("mate FEN");
        let mut legal_move = Board::from_fen("k7/8/8/8/8/8/8/K7 w - - 0 1").expect("legal-move FEN");
        let stalemate_hash = zobrist.hash_position(&stalemate);
        let mate_hash = zobrist.hash_position(&mate);
        let legal_move_hash = zobrist.hash_position(&legal_move);

        assert_eq!(alphabeta(&mut ctx, &zobrist, &mut stalemate, 0, -INFINITY, INFINITY, 0, false, stalemate_hash, true), 0);
        assert_eq!(alphabeta(&mut ctx, &zobrist, &mut mate, 0, -INFINITY, INFINITY, 0, false, mate_hash, true), -MATE_SCORE);
        assert!(ctx.has_legal_move(&legal_move));
        let score = alphabeta(&mut ctx, &zobrist, &mut legal_move, 0, -INFINITY, INFINITY, 0, false, legal_move_hash, true);
        assert!(score.abs() < MATE_SCORE, "a legal horizon position must enter quiescence");
    }

    #[test]
    fn non_mate_scores_are_not_changed() {
        for score in [-1200, -35, 0, 42, 1300] {
            assert_eq!(score_to_tt(score, 8), score);
            assert_eq!(score_from_tt(score, 8), score);
        }
    }

    #[test]
    fn draw_score_is_negative_contempt_for_side_to_move() {
        assert_eq!(draw_score(25), -25);
        assert_eq!(draw_score(0), 0);
        assert_eq!(draw_score(-12), -12);
    }

    #[test]
    fn mate_distance_pruning_tightens_bounds_near_mate_scores() {
        let (alpha, beta) = apply_mate_distance_pruning(-INFINITY, INFINITY, 6)
            .expect("bounds should remain valid");

        assert_eq!(alpha, -MATE_SCORE + 6);
        assert_eq!(beta, MATE_SCORE - 7);
    }

    #[test]
    fn mate_distance_pruning_tightens_consistently_at_deeper_ply() {
        let shallow = apply_mate_distance_pruning(-INFINITY, INFINITY, 2)
            .expect("shallow bounds should remain valid");
        let deeper = apply_mate_distance_pruning(-INFINITY, INFINITY, 8)
            .expect("deeper bounds should remain valid");

        assert!(deeper.0 > shallow.0, "deeper losing mate bound should be tighter");
        assert!(deeper.1 < shallow.1, "deeper winning mate bound should be tighter");
    }

    #[test]
    fn mate_distance_pruning_can_cut_off_invalid_window() {
        let result = apply_mate_distance_pruning(MATE_SCORE - 3, INFINITY, 4);
        assert!(result.is_none(), "window should collapse when alpha already exceeds legal mate bound");
    }

    #[test]
    fn null_move_hash_clears_en_passant_file() {
        let zobrist = ZobristHash::new();
        let board = Board::from_fen("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").expect("valid FEN");
        let position_hash = zobrist.hash_position(&board);

        let mut after_null = board.clone();
        after_null.white_to_move = !after_null.white_to_move;
        after_null.en_passant_square = -1;

        let expected = zobrist.hash_position(&after_null);
        let actual = zobrist.hash_after_null_move(position_hash, board.en_passant_square);

        assert_eq!(actual, expected, "null move hash should match board state after clearing en passant");
    }

    #[test]
    fn null_move_hash_matches_side_flip_without_en_passant() {
        let zobrist = ZobristHash::new();
        let board = Board::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 1").expect("valid FEN");
        let position_hash = zobrist.hash_position(&board);

        let mut after_null = board.clone();
        after_null.white_to_move = !after_null.white_to_move;

        let expected = zobrist.hash_position(&after_null);
        let actual = zobrist.hash_after_null_move(position_hash, board.en_passant_square);

        assert_eq!(actual, expected, "null move hash should reduce to a side flip when no en passant square exists");
    }

    #[test]
    fn null_move_requires_static_eval_to_support_beta_cutoff() {
        assert!(should_try_null_move(true, true, false, false, 4, true, 30, 30));
        assert!(!should_try_null_move(true, true, false, false, 4, true, 30, -50));
    }

    #[test]
    fn null_move_is_disabled_near_mate_bounds() {
        assert!(!should_try_null_move(
            true,
            true,
            false,
            false,
            5,
            true,
            MATE_SCORE - 4,
            MATE_SCORE - 4,
        ));
    }

    #[test]
    fn null_move_respects_search_safety_guards() {
        assert!(!should_try_null_move(false, true, false, false, 4, true, 30, 30));
        assert!(!should_try_null_move(true, false, false, false, 4, true, 30, 30));
        assert!(!should_try_null_move(true, true, true, false, 4, true, 30, 30));
        assert!(!should_try_null_move(true, true, false, true, 4, true, 30, 30));
        assert!(!should_try_null_move(true, true, false, false, 2, true, 30, 30));
        assert!(!should_try_null_move(true, true, false, false, 4, false, 30, 30));
    }

    #[test]
    fn quiescence_searches_quiet_evasions_when_in_check() {
        let mut ctx = TestSearchContext::new();
        let zobrist = ZobristHash::new();
        let mut board = Board::from_fen("k3r3/8/8/8/8/8/8/4K3 w - - 0 1").expect("valid FEN");

        assert!(ctx.is_in_check(&board));
        quiescence(&mut ctx, &zobrist, &mut board, -INFINITY, INFINITY);

        assert!(ctx.nodes > 1, "quiescence should search quiet evasions instead of accepting stand pat");
        assert!(ctx.quiescence_check_nodes > 0, "diagnostics should record qsearch check nodes");
        assert!(ctx.quiescence_evasion_moves > 0, "diagnostics should count quiet evasion candidates");
    }

    #[test]
    fn quiescence_skips_illegal_pinned_tactical_moves() {
        let mut ctx = TestSearchContext::new();
        let zobrist = ZobristHash::new();
        let mut board = Board::from_fen("k3r3/8/8/8/8/5p2/4B3/4K3 w - - 0 1").expect("valid FEN");

        assert!(!ctx.is_in_check(&board));
        quiescence(&mut ctx, &zobrist, &mut board, -INFINITY, INFINITY);

        assert_eq!(ctx.nodes, 1, "illegal pinned captures should be skipped before recursion");
        assert!(ctx.quiescence_capture_moves > 0, "pseudo-legal tactical candidates should be counted");
    }

    #[test]
    fn lmr_skips_checking_and_high_history_moves() {
        assert!(!should_reduce_late_move(true, 5, 6, true, false, true, false, 0));
        assert!(!should_reduce_late_move(
            true,
            5,
            6,
            true,
            false,
            false,
            false,
            LMR_HISTORY_KEEP_FULL_DEPTH,
        ));
        assert!(should_reduce_late_move(
            true,
            5,
            LMR_FULL_DEPTH_MOVES,
            true,
            false,
            false,
            false,
            0,
        ));
    }

    #[test]
    fn lmr_skips_killer_moves() {
        assert!(!should_reduce_late_move(true, 5, 6, true, false, false, true, 0));
    }

    #[test]
    fn lmr_requires_late_quiet_safe_moves() {
        assert!(!should_reduce_late_move(false, 5, 6, true, false, false, false, 0));
        assert!(!should_reduce_late_move(true, 2, 6, true, false, false, false, 0));
        assert!(!should_reduce_late_move(
            true,
            5,
            LMR_FULL_DEPTH_MOVES - 1,
            true,
            false,
            false,
            false,
            0,
        ));
        assert!(!should_reduce_late_move(true, 5, 6, false, false, false, false, 0));
        assert!(!should_reduce_late_move(true, 5, 6, true, true, false, false, 0));
        assert!(should_reduce_late_move(
            true,
            5,
            LMR_FULL_DEPTH_MOVES,
            true,
            false,
            false,
            false,
            0,
        ));
    }

    #[test]
    fn futility_pruning_requires_late_quiet_low_depth_move() {
        assert!(should_apply_futility_prune(true, 1, 2, false, true, -400, 0));
        assert!(!should_apply_futility_prune(false, 1, 2, false, true, -400, 0));
        assert!(!should_apply_futility_prune(true, 0, 2, false, true, -400, 0));
        assert!(!should_apply_futility_prune(true, 1, 4, false, true, -400, 0));
        assert!(!should_apply_futility_prune(true, 1, 2, true, true, -400, 0));
        assert!(!should_apply_futility_prune(true, 1, 2, false, false, -400, 0));
    }

    #[test]
    fn futility_pruning_requires_static_eval_plus_margin_below_alpha() {
        assert!(should_apply_futility_prune(true, 3, 3, false, true, -600, -100));
        assert!(!should_apply_futility_prune(true, 3, 3, false, true, -200, -100));
    }

    #[test]
    fn aspiration_fail_low_only_widens_lower_bound() {
        let (alpha, beta, delta) = widen_aspiration_window(50, 150, 40, 50);

        assert_eq!(alpha, 0);
        assert_eq!(beta, 150);
        assert_eq!(delta, 100);
    }

    #[test]
    fn aspiration_fail_high_only_widens_upper_bound() {
        let (alpha, beta, delta) = widen_aspiration_window(50, 150, 180, 50);

        assert_eq!(alpha, 50);
        assert_eq!(beta, 200);
        assert_eq!(delta, 100);
    }

    #[test]
    fn aspiration_window_is_clamped_to_search_infinity() {
        let (alpha, beta, delta) = widen_aspiration_window(-INFINITY + 10, INFINITY - 10, -INFINITY, INFINITY / 4);

        assert_eq!(alpha, -INFINITY);
        assert_eq!(beta, INFINITY - 10);
        assert_eq!(delta, INFINITY / 2);
    }

    #[test]
    fn root_diversification_rotates_moves_after_tt_move() {
        let moves = vec![
            Move::new(0, 1),
            Move::new(1, 2),
            Move::new(2, 3),
            Move::new(3, 4),
        ];

        let diversified = diversify_root_moves(moves, 1, Some(Move::new(0, 1)));

        assert_eq!(diversified[0], Move::new(0, 1));
        assert_eq!(diversified[1], Move::new(2, 3));
        assert_eq!(diversified[2], Move::new(3, 4));
        assert_eq!(diversified[3], Move::new(1, 2));
    }

    #[test]
    fn root_diversification_is_noop_without_offset() {
        let moves = vec![Move::new(0, 1), Move::new(1, 2)];
        let diversified = diversify_root_moves(moves.clone(), 0, None);
        assert_eq!(diversified, moves);
    }
}
