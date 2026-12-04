//! OpusChess - Position Evaluation Module
//!
//! This module provides static evaluation of chess positions considering:
//! - Material balance
//! - Piece positioning (piece-square tables)
//! - Pawn structure (doubled, isolated, passed pawns)
//! - King safety
//! - Piece mobility
//! - Bishop pair bonus

use crate::types::*;
use crate::board::{Board, Move};
use crate::move_generator::MoveGenerator;

// ============================================================================
// PIECE VALUES
// ============================================================================

pub const PIECE_VALUES: [i32; 7] = [
    0,      // EMPTY
    100,    // PAWN
    320,    // KNIGHT
    330,    // BISHOP
    500,    // ROOK
    900,    // QUEEN
    20000,  // KING
];

// ============================================================================
// PIECE-SQUARE TABLES
// ============================================================================

// Pawn PST - encourages central control and advancement
const PAWN_PST: [i32; 64] = [
    0,   0,   0,   0,   0,   0,   0,   0,   // Rank 1
    5,  10,  10, -20, -20,  10,  10,   5,   // Rank 2
    5,  -5, -10,   0,   0, -10,  -5,   5,   // Rank 3
    0,   0,   0,  20,  20,   0,   0,   0,   // Rank 4
    5,   5,  10,  25,  25,  10,   5,   5,   // Rank 5
   10,  10,  20,  30,  30,  20,  10,  10,   // Rank 6
   50,  50,  50,  50,  50,  50,  50,  50,   // Rank 7
    0,   0,   0,   0,   0,   0,   0,   0,   // Rank 8
];

// Knight PST - encourages central positioning
const KNIGHT_PST: [i32; 64] = [
   -50, -40, -30, -30, -30, -30, -40, -50,
   -40, -20,   0,   5,   5,   0, -20, -40,
   -30,   5,  10,  15,  15,  10,   5, -30,
   -30,   0,  15,  20,  20,  15,   0, -30,
   -30,   5,  15,  20,  20,  15,   5, -30,
   -30,   0,  10,  15,  15,  10,   0, -30,
   -40, -20,   0,   0,   0,   0, -20, -40,
   -50, -40, -30, -30, -30, -30, -40, -50,
];

// Bishop PST
const BISHOP_PST: [i32; 64] = [
   -20, -10, -10, -10, -10, -10, -10, -20,
   -10,   5,   0,   0,   0,   0,   5, -10,
   -10,  10,  10,  10,  10,  10,  10, -10,
   -10,   0,  10,  10,  10,  10,   0, -10,
   -10,   5,   5,  10,  10,   5,   5, -10,
   -10,   0,   5,  10,  10,   5,   0, -10,
   -10,   0,   0,   0,   0,   0,   0, -10,
   -20, -10, -10, -10, -10, -10, -10, -20,
];

// Rook PST
const ROOK_PST: [i32; 64] = [
    0,   0,   0,   5,   5,   0,   0,   0,
   -5,   0,   0,   0,   0,   0,   0,  -5,
   -5,   0,   0,   0,   0,   0,   0,  -5,
   -5,   0,   0,   0,   0,   0,   0,  -5,
   -5,   0,   0,   0,   0,   0,   0,  -5,
   -5,   0,   0,   0,   0,   0,   0,  -5,
    5,  10,  10,  10,  10,  10,  10,   5,
    0,   0,   0,   0,   0,   0,   0,   0,
];

// Queen PST
const QUEEN_PST: [i32; 64] = [
   -20, -10, -10,  -5,  -5, -10, -10, -20,
   -10,   0,   5,   0,   0,   0,   0, -10,
   -10,   5,   5,   5,   5,   5,   0, -10,
     0,   0,   5,   5,   5,   5,   0,  -5,
    -5,   0,   5,   5,   5,   5,   0,  -5,
   -10,   0,   5,   5,   5,   5,   0, -10,
   -10,   0,   0,   0,   0,   0,   0, -10,
   -20, -10, -10,  -5,  -5, -10, -10, -20,
];

// King middlegame PST
const KING_MIDDLEGAME_PST: [i32; 64] = [
    20,  30,  10,   0,   0,  10,  30,  20,
    20,  20,   0,   0,   0,   0,  20,  20,
   -10, -20, -20, -20, -20, -20, -20, -10,
   -20, -30, -30, -40, -40, -30, -30, -20,
   -30, -40, -40, -50, -50, -40, -40, -30,
   -30, -40, -40, -50, -50, -40, -40, -30,
   -30, -40, -40, -50, -50, -40, -40, -30,
   -30, -40, -40, -50, -50, -40, -40, -30,
];

// King endgame PST
const KING_ENDGAME_PST: [i32; 64] = [
   -50, -30, -30, -30, -30, -30, -30, -50,
   -30, -30,   0,   0,   0,   0, -30, -30,
   -30, -10,  20,  30,  30,  20, -10, -30,
   -30, -10,  30,  40,  40,  30, -10, -30,
   -30, -10,  30,  40,  40,  30, -10, -30,
   -30, -10,  20,  30,  30,  20, -10, -30,
   -30, -20, -10,   0,   0, -10, -20, -30,
   -50, -40, -30, -20, -20, -30, -40, -50,
];

// ============================================================================
// EVALUATION BONUSES/PENALTIES
// ============================================================================

const DOUBLED_PAWN_PENALTY: i32 = -15;
const ISOLATED_PAWN_PENALTY: i32 = -20;
const BACKWARD_PAWN_MG_PENALTY: i32 = -8;
const BACKWARD_PAWN_EG_PENALTY: i32 = -6;
const PAWN_ISLAND_PENALTY: i32 = -8;
const PASSED_PAWN_MG_BONUS: [i32; 8] = [0, 10, 20, 35, 60, 90, 120, 0];
const PASSED_PAWN_EG_BONUS: [i32; 8] = [0, 20, 35, 60, 100, 150, 220, 0];
const PASSED_PAWN_BLOCKED_MG_PENALTY: i32 = -16;
const PASSED_PAWN_BLOCKED_EG_PENALTY: i32 = -32;
const PASSED_PAWN_SUPPORTED_MG_BONUS: i32 = 8;
const PASSED_PAWN_SUPPORTED_EG_BONUS: i32 = 18;
const PASSED_PAWN_KING_DISTANCE_EG_WEIGHT: i32 = 6;
const CANDIDATE_PASSER_MG_BONUS: [i32; 8] = [0, 5, 10, 18, 28, 45, 60, 0];
const CANDIDATE_PASSER_EG_BONUS: [i32; 8] = [0, 8, 15, 28, 45, 70, 100, 0];
const PAWN_CHAIN_BONUS: i32 = 5;

const BISHOP_PAIR_BONUS: i32 = 50;
const ROOK_ON_OPEN_FILE_BONUS: i32 = 25;
const ROOK_ON_SEMI_OPEN_FILE_BONUS: i32 = 15;
const ROOK_ON_7TH_RANK_BONUS: i32 = 30;
const CONNECTED_ROOKS_BONUS: i32 = 20;
const QUEEN_ROOK_BATTERY_BONUS: i32 = 18;
const ROOK_BEHIND_PASSER_MG_BONUS: i32 = 14;
const ROOK_BEHIND_PASSER_EG_BONUS: i32 = 24;
const KNIGHT_CORE_CENTER_BONUS: i32 = 12;
const ENDGAME_ACTIVE_KING_BONUS: i32 = 6;
const OPPOSITE_BISHOPS_DRAWISH_DIVISOR: i32 = 4;
const KING_SHIELD_BONUS: i32 = 12;
const KING_ADVANCED_SHIELD_BONUS: i32 = 6;
const KING_SEMI_OPEN_FILE_PENALTY: i32 = -10;
const KING_OPEN_FILE_PENALTY: i32 = -18;
const KING_ATTACKER_WEIGHTS: [i32; 7] = [0, 6, 18, 18, 24, 32, 0];
const KING_ATTACKER_PAIR_BONUS: i32 = 12;
const KNIGHT_OUTPOST_BONUS: i32 = 24;
const BISHOP_OUTPOST_BONUS: i32 = 16;
const BAD_BISHOP_PAWN_PENALTY: i32 = -4;
const SPACE_MINOR_BONUS: i32 = 8;
const SPACE_PAWN_BONUS: i32 = 4;

const KNIGHT_MOBILITY_BONUS: i32 = 4;
const BISHOP_MOBILITY_BONUS: i32 = 5;
const ROOK_MOBILITY_BONUS: i32 = 3;
const QUEEN_MOBILITY_BONUS: i32 = 2;

const CENTER_SQUARES: [usize; 4] = [27, 28, 35, 36];
const CENTER_PAWN_BONUS: i32 = 15;
const ENDGAME_CENTER_PAWN_BONUS: i32 = 5;

const TOTAL_PHASE: i32 = 24;
const KNIGHT_PHASE: i32 = 1;
const BISHOP_PHASE: i32 = 1;
const ROOK_PHASE: i32 = 2;
const QUEEN_PHASE: i32 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalTerm {
    pub middlegame: i32,
    pub endgame: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvalBreakdown {
    pub phase: i32,
    pub material_pst: EvalTerm,
    pub pawns: EvalTerm,
    pub pieces: EvalTerm,
    pub mobility: EvalTerm,
    pub center: EvalTerm,
    pub king_safety: EvalTerm,
    pub positional: EvalTerm,
}

impl EvalBreakdown {
    pub fn blended_score(&self) -> i32 {
        blend_by_phase(self.middlegame_total(), self.endgame_total(), self.phase)
    }

    pub fn side_to_move_score(&self, board: &Board) -> i32 {
        let score = self.blended_score();
        if board.white_to_move { score } else { -score }
    }

    pub fn middlegame_total(&self) -> i32 {
        self.material_pst.middlegame
            + self.pawns.middlegame
            + self.pieces.middlegame
            + self.mobility.middlegame
            + self.center.middlegame
            + self.king_safety.middlegame
            + self.positional.middlegame
    }

    pub fn endgame_total(&self) -> i32 {
        self.material_pst.endgame
            + self.pawns.endgame
            + self.pieces.endgame
            + self.mobility.endgame
            + self.center.endgame
            + self.king_safety.endgame
            + self.positional.endgame
    }
}

// ============================================================================
// HELPER FUNCTIONS
// ============================================================================

fn pst_index(sq: usize, is_white: bool) -> usize {
    let index = if is_white {
        sq
    } else {
        let rank = sq / 8;
        let file = sq % 8;
        (7 - rank) * 8 + file
    };

    index
}

/// Get piece-square table values for middlegame and endgame.
fn get_pst_values(piece_type: u8, sq: usize, is_white: bool) -> (i32, i32) {
    let index = pst_index(sq, is_white);
    match piece_type {
        PAWN => (PAWN_PST[index], PAWN_PST[index]),
        KNIGHT => (KNIGHT_PST[index], KNIGHT_PST[index]),
        BISHOP => (BISHOP_PST[index], BISHOP_PST[index]),
        ROOK => (ROOK_PST[index], ROOK_PST[index]),
        QUEEN => (QUEEN_PST[index], QUEEN_PST[index]),
        KING => (KING_MIDDLEGAME_PST[index], KING_ENDGAME_PST[index]),
        _ => (0, 0),
    }
}

fn game_phase(board: &Board) -> i32 {
    let mut phase = 0;

    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece == EMPTY {
            continue;
        }

        phase += match get_piece_type(piece) {
            KNIGHT => KNIGHT_PHASE,
            BISHOP => BISHOP_PHASE,
            ROOK => ROOK_PHASE,
            QUEEN => QUEEN_PHASE,
            _ => 0,
        };
    }

    phase.min(TOTAL_PHASE)
}

fn blend_by_phase(middlegame: i32, endgame: i32, phase: i32) -> i32 {
    (middlegame * phase + endgame * (TOTAL_PHASE - phase)) / TOTAL_PHASE
}

/// Get pawn positions for each color
fn get_pawn_positions(board: &Board) -> (Vec<usize>, Vec<usize>) {
    let mut white_pawns = Vec::new();
    let mut black_pawns = Vec::new();

    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece == WHITE_PAWN {
            white_pawns.push(sq);
        } else if piece == BLACK_PAWN {
            black_pawns.push(sq);
        }
    }

    (white_pawns, black_pawns)
}

fn count_pawn_islands(files: &[u8; 8]) -> usize {
    let mut islands = 0;
    let mut in_island = false;

    for &count in files {
        if count > 0 {
            if !in_island {
                islands += 1;
                in_island = true;
            }
        } else {
            in_island = false;
        }
    }

    islands
}

fn pawn_file_presence(pawns: &[usize]) -> [bool; 8] {
    let mut files = [false; 8];
    for &sq in pawns {
        files[sq % 8] = true;
    }
    files
}

fn has_adjacent_pawn_support(pawns: &[usize], file: usize, rank: usize, is_white: bool) -> bool {
    pawns.iter().copied().any(|sq| {
        let pawn_file = sq % 8;
        let pawn_rank = sq / 8;
        pawn_file.abs_diff(file) == 1
            && if is_white { pawn_rank + 1 == rank } else { pawn_rank == rank + 1 }
    })
}

fn enemy_pawns_ahead_on_same_file(board: &Board, file: usize, rank: usize, is_white: bool) -> usize {
    if is_white {
        ((rank + 1)..8)
            .filter(|&check_rank| board.squares[check_rank * 8 + file] == BLACK_PAWN)
            .count()
    } else {
        (0..rank)
            .filter(|&check_rank| board.squares[check_rank * 8 + file] == WHITE_PAWN)
            .count()
    }
}

fn enemy_pawns_ahead_on_adjacent_files(board: &Board, file: usize, rank: usize, is_white: bool) -> usize {
    let mut count = 0;

    for check_file in file.saturating_sub(1)..=(file + 1).min(7) {
        if check_file == file {
            continue;
        }

        if is_white {
            count += ((rank + 1)..8)
                .filter(|&check_rank| board.squares[check_rank * 8 + check_file] == BLACK_PAWN)
                .count();
        } else {
            count += (0..rank)
                .filter(|&check_rank| board.squares[check_rank * 8 + check_file] == WHITE_PAWN)
                .count();
        }
    }

    count
}

fn front_square_controlled_by_enemy_pawn(board: &Board, file: usize, rank: usize, is_white: bool) -> bool {
    if is_white {
        if rank >= 7 {
            return false;
        }
        let target_rank = rank + 1;
        (file > 0 && target_rank < 7 && board.squares[(target_rank + 1) * 8 + (file - 1)] == BLACK_PAWN)
            || (file < 7 && target_rank < 7 && board.squares[(target_rank + 1) * 8 + (file + 1)] == BLACK_PAWN)
    } else {
        if rank == 0 {
            return false;
        }
        let target_rank = rank - 1;
        (file > 0 && target_rank > 0 && board.squares[(target_rank - 1) * 8 + (file - 1)] == WHITE_PAWN)
            || (file < 7 && target_rank > 0 && board.squares[(target_rank - 1) * 8 + (file + 1)] == WHITE_PAWN)
    }
}

fn is_backward_pawn(board: &Board, sq: usize, own_pawns: &[usize], is_white: bool) -> bool {
    let file = sq % 8;
    let rank = sq / 8;

    if has_adjacent_pawn_support(own_pawns, file, rank, is_white) {
        return false;
    }

    let front_sq = if is_white {
        if rank >= 7 {
            return false;
        }
        sq + 8
    } else {
        if rank == 0 {
            return false;
        }
        sq - 8
    };

    let front_blocked = board.squares[front_sq] != EMPTY;
    let front_controlled = front_square_controlled_by_enemy_pawn(board, file, rank, is_white);

    front_blocked || front_controlled
}

fn is_candidate_passer(board: &Board, sq: usize, own_pawns: &[usize], is_white: bool) -> bool {
    let file = sq % 8;
    let rank = sq / 8;
    let adjacent_enemy_ahead = enemy_pawns_ahead_on_adjacent_files(board, file, rank, is_white);
    if adjacent_enemy_ahead > 0 {
        return false;
    }

    let same_file_enemy_ahead = enemy_pawns_ahead_on_same_file(board, file, rank, is_white);
    if same_file_enemy_ahead == 0 {
        return false;
    }

    let support = own_pawns.iter().copied().filter(|&other_sq| {
        let other_file = other_sq % 8;
        let other_rank = other_sq / 8;
        other_file.abs_diff(file) == 1
            && if is_white { other_rank <= rank } else { other_rank >= rank }
    }).count();

    support >= same_file_enemy_ahead
}

fn is_passed_pawn(board: &Board, file: usize, rank: usize, is_white: bool) -> bool {
    for check_file in file.saturating_sub(1)..=(file + 1).min(7) {
        if is_white {
            for check_rank in (rank + 1)..8 {
                if board.squares[check_rank * 8 + check_file] == BLACK_PAWN {
                    return false;
                }
            }
        } else {
            for check_rank in 0..rank {
                if board.squares[check_rank * 8 + check_file] == WHITE_PAWN {
                    return false;
                }
            }
        }
    }

    true
}

fn square_distance(a: usize, b: usize) -> i32 {
    let file_a = a % 8;
    let rank_a = a / 8;
    let file_b = b % 8;
    let rank_b = b / 8;

    file_a.abs_diff(file_b).max(rank_a.abs_diff(rank_b)) as i32
}

fn passed_pawn_refinement(
    board: &Board,
    sq: usize,
    own_pawns: &[usize],
    is_white: bool,
    own_king: Option<usize>,
    enemy_king: Option<usize>,
) -> (i32, i32) {
    let file = sq % 8;
    let rank = sq / 8;
    let mut middlegame = 0;
    let mut endgame = 0;

    let front_sq = if is_white {
        (rank < 7).then_some(sq + 8)
    } else {
        (rank > 0).then_some(sq - 8)
    };

    if front_sq.is_some_and(|front| board.squares[front] != EMPTY) {
        middlegame += PASSED_PAWN_BLOCKED_MG_PENALTY;
        endgame += PASSED_PAWN_BLOCKED_EG_PENALTY;
    }

    let supported = own_pawns.iter().copied().any(|other_sq| {
        let other_file = other_sq % 8;
        let other_rank = other_sq / 8;
        other_sq != sq
            && other_file.abs_diff(file) == 1
            && if is_white { other_rank <= rank } else { other_rank >= rank }
    });

    if supported {
        middlegame += PASSED_PAWN_SUPPORTED_MG_BONUS;
        endgame += PASSED_PAWN_SUPPORTED_EG_BONUS;
    }

    if let (Some(own_king), Some(enemy_king)) = (own_king, enemy_king) {
        let promotion_sq = if is_white { 56 + file } else { file };
        let own_distance = square_distance(own_king, promotion_sq);
        let enemy_distance = square_distance(enemy_king, promotion_sq);
        let king_race = (enemy_distance - own_distance).clamp(-4, 4);
        endgame += king_race * PASSED_PAWN_KING_DISTANCE_EG_WEIGHT;
    }

    (middlegame, endgame)
}

/// Evaluate pawn structure
#[cfg(test)]
fn evaluate_pawn_structure(board: &Board, white_pawns: &[usize], black_pawns: &[usize]) -> (i32, i32) {
    evaluate_pawn_structure_with_kings(
        board,
        white_pawns,
        black_pawns,
        board.find_king(true),
        board.find_king(false),
    )
}

fn evaluate_pawn_structure_with_kings(
    board: &Board,
    white_pawns: &[usize],
    black_pawns: &[usize],
    white_king: Option<usize>,
    black_king: Option<usize>,
) -> (i32, i32) {
    let mut middlegame = 0;
    let mut endgame = 0;

    // Count pawns per file for each side
    let mut white_files = [0u8; 8];
    let mut black_files = [0u8; 8];

    for &sq in white_pawns {
        white_files[sq % 8] += 1;
    }
    for &sq in black_pawns {
        black_files[sq % 8] += 1;
    }

    let white_islands = count_pawn_islands(&white_files);
    let black_islands = count_pawn_islands(&black_files);
    middlegame += (white_islands as i32 - black_islands as i32) * PAWN_ISLAND_PENALTY;
    endgame += (white_islands as i32 - black_islands as i32) * PAWN_ISLAND_PENALTY;

    // Evaluate white pawns
    for &sq in white_pawns {
        let file = sq % 8;
        let rank = sq / 8;

        // Doubled pawns
        if white_files[file] > 1 {
            middlegame += DOUBLED_PAWN_PENALTY;
            endgame += DOUBLED_PAWN_PENALTY;
        }

        // Isolated pawns
        let has_neighbor = (file > 0 && white_files[file - 1] > 0)
                        || (file < 7 && white_files[file + 1] > 0);
        if !has_neighbor {
            middlegame += ISOLATED_PAWN_PENALTY;
            endgame += ISOLATED_PAWN_PENALTY;
        }

        let is_passed = is_passed_pawn(board, file, rank, true);
        if is_passed {
            middlegame += PASSED_PAWN_MG_BONUS[rank];
            endgame += PASSED_PAWN_EG_BONUS[rank];
            let (refined_mg, refined_eg) =
                passed_pawn_refinement(board, sq, white_pawns, true, white_king, black_king);
            middlegame += refined_mg;
            endgame += refined_eg;
        } else if is_candidate_passer(board, sq, white_pawns, true) {
            middlegame += CANDIDATE_PASSER_MG_BONUS[rank];
            endgame += CANDIDATE_PASSER_EG_BONUS[rank];
        }

        if is_backward_pawn(board, sq, white_pawns, true) {
            middlegame += BACKWARD_PAWN_MG_PENALTY;
            endgame += BACKWARD_PAWN_EG_PENALTY;
        }

        // Pawn chain
        if sq >= 9 {
            let defender1 = sq - 9;
            let defender2 = sq - 7;
            if (file > 0 && board.squares[defender1] == WHITE_PAWN)
               || (file < 7 && board.squares[defender2] == WHITE_PAWN) {
                middlegame += PAWN_CHAIN_BONUS;
                endgame += PAWN_CHAIN_BONUS;
            }
        }
    }

    // Evaluate black pawns (mirror the logic)
    for &sq in black_pawns {
        let file = sq % 8;
        let rank = sq / 8;

        // Doubled pawns
        if black_files[file] > 1 {
            middlegame -= DOUBLED_PAWN_PENALTY;
            endgame -= DOUBLED_PAWN_PENALTY;
        }

        // Isolated pawns
        let has_neighbor = (file > 0 && black_files[file - 1] > 0)
                        || (file < 7 && black_files[file + 1] > 0);
        if !has_neighbor {
            middlegame -= ISOLATED_PAWN_PENALTY;
            endgame -= ISOLATED_PAWN_PENALTY;
        }

        let is_passed = is_passed_pawn(board, file, rank, false);
        if is_passed {
            middlegame -= PASSED_PAWN_MG_BONUS[7 - rank];
            endgame -= PASSED_PAWN_EG_BONUS[7 - rank];
            let (refined_mg, refined_eg) =
                passed_pawn_refinement(board, sq, black_pawns, false, black_king, white_king);
            middlegame -= refined_mg;
            endgame -= refined_eg;
        } else if is_candidate_passer(board, sq, black_pawns, false) {
            middlegame -= CANDIDATE_PASSER_MG_BONUS[7 - rank];
            endgame -= CANDIDATE_PASSER_EG_BONUS[7 - rank];
        }

        if is_backward_pawn(board, sq, black_pawns, false) {
            middlegame -= BACKWARD_PAWN_MG_PENALTY;
            endgame -= BACKWARD_PAWN_EG_PENALTY;
        }

        // Pawn chain
        if sq <= 54 {
            let defender1 = sq + 9;
            let defender2 = sq + 7;
            if (file < 7 && defender1 < 64 && board.squares[defender1] == BLACK_PAWN)
               || (file > 0 && board.squares[defender2] == BLACK_PAWN) {
                middlegame -= PAWN_CHAIN_BONUS;
                endgame -= PAWN_CHAIN_BONUS;
            }
        }
    }

    (middlegame, endgame)
}

/// Evaluate piece activity
fn evaluate_pieces(board: &Board, white_pawns: &[usize], black_pawns: &[usize]) -> (i32, i32) {
    let mut middlegame = 0;
    let mut endgame = 0;
    let mut white_bishops = 0;
    let mut black_bishops = 0;

    let white_pawn_files = pawn_file_presence(white_pawns);
    let black_pawn_files = pawn_file_presence(black_pawns);

    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece == EMPTY {
            continue;
        }

        let piece_type = get_piece_type(piece);
        let is_white = get_piece_color(piece) == WHITE;
        let file = sq % 8;
        let rank = sq / 8;

        if piece_type == BISHOP {
            if is_white { white_bishops += 1; } else { black_bishops += 1; }
        } else if piece_type == ROOK {
            if is_white {
                // Rook on open file
                if !white_pawn_files[file] && !black_pawn_files[file] {
                    middlegame += ROOK_ON_OPEN_FILE_BONUS;
                    endgame += ROOK_ON_OPEN_FILE_BONUS;
                } else if !white_pawn_files[file] {
                    middlegame += ROOK_ON_SEMI_OPEN_FILE_BONUS;
                    endgame += ROOK_ON_SEMI_OPEN_FILE_BONUS;
                }
                // Rook on 7th rank
                if rank == 6 {
                    middlegame += ROOK_ON_7TH_RANK_BONUS;
                    endgame += ROOK_ON_7TH_RANK_BONUS;
                }
            } else {
                if !white_pawn_files[file] && !black_pawn_files[file] {
                    middlegame -= ROOK_ON_OPEN_FILE_BONUS;
                    endgame -= ROOK_ON_OPEN_FILE_BONUS;
                } else if !black_pawn_files[file] {
                    middlegame -= ROOK_ON_SEMI_OPEN_FILE_BONUS;
                    endgame -= ROOK_ON_SEMI_OPEN_FILE_BONUS;
                }
                if rank == 1 {
                    middlegame -= ROOK_ON_7TH_RANK_BONUS;
                    endgame -= ROOK_ON_7TH_RANK_BONUS;
                }
            }
        }
    }

    // Bishop pair
    if white_bishops >= 2 { middlegame += BISHOP_PAIR_BONUS; endgame += BISHOP_PAIR_BONUS; }
    if black_bishops >= 2 { middlegame -= BISHOP_PAIR_BONUS; endgame -= BISHOP_PAIR_BONUS; }

    (middlegame, endgame)
}

/// Count mobility for a piece (simplified)
fn count_mobility(board: &Board, sq: usize, piece_type: u8, is_white: bool) -> i32 {
    let mut moves = 0i32;
    let file = sq % 8;
    let color = if is_white { WHITE } else { BLACK };

    const KNIGHT_OFFSETS: [i32; 8] = [17, 15, 10, 6, -6, -10, -15, -17];
    const BISHOP_DIRS: [i32; 4] = [7, 9, -7, -9];
    const ROOK_DIRS: [i32; 4] = [8, -8, 1, -1];
    const QUEEN_DIRS: [i32; 8] = [8, -8, 1, -1, 7, 9, -7, -9];

    match piece_type {
        KNIGHT => {
            for &offset in &KNIGHT_OFFSETS {
                let to_sq_i32 = sq as i32 + offset;
                if to_sq_i32 < 0 || to_sq_i32 >= 64 { continue; }
                let to_sq = to_sq_i32 as usize;
                if (to_sq % 8).abs_diff(file) > 2 { continue; }
                let target = board.squares[to_sq];
                if target == EMPTY || get_piece_color(target) != color {
                    moves += 1;
                }
            }
        }
        BISHOP => {
            for &d in &BISHOP_DIRS {
                let mut current = sq;
                loop {
                    let curr_file = current % 8;
                    let next_sq_i32 = current as i32 + d;
                    if next_sq_i32 < 0 || next_sq_i32 >= 64 { break; }
                    let next_sq = next_sq_i32 as usize;
                    if (next_sq % 8).abs_diff(curr_file) != 1 { break; }
                    let target = board.squares[next_sq];
                    if target == EMPTY {
                        moves += 1;
                        current = next_sq;
                    } else {
                        if get_piece_color(target) != color { moves += 1; }
                        break;
                    }
                }
            }
        }
        ROOK => {
            for &d in &ROOK_DIRS {
                let mut current = sq;
                loop {
                    let curr_file = current % 8;
                    let next_sq_i32 = current as i32 + d;
                    if next_sq_i32 < 0 || next_sq_i32 >= 64 { break; }
                    let next_sq = next_sq_i32 as usize;
                    if (d == 1 || d == -1) && (next_sq % 8).abs_diff(curr_file) != 1 { break; }
                    let target = board.squares[next_sq];
                    if target == EMPTY {
                        moves += 1;
                        current = next_sq;
                    } else {
                        if get_piece_color(target) != color { moves += 1; }
                        break;
                    }
                }
            }
        }
        QUEEN => {
            for &d in &QUEEN_DIRS {
                let mut current = sq;
                loop {
                    let curr_file = current % 8;
                    let next_sq_i32 = current as i32 + d;
                    if next_sq_i32 < 0 || next_sq_i32 >= 64 { break; }
                    let next_sq = next_sq_i32 as usize;
                    if (d == 1 || d == -1 || d == 7 || d == -9 || d == 9 || d == -7)
                       && (next_sq % 8).abs_diff(curr_file) != 1 { break; }
                    let target = board.squares[next_sq];
                    if target == EMPTY {
                        moves += 1;
                        current = next_sq;
                    } else {
                        if get_piece_color(target) != color { moves += 1; }
                        break;
                    }
                }
            }
        }
        _ => {}
    }

    moves
}

/// Evaluate piece mobility
fn evaluate_mobility(board: &Board) -> (i32, i32) {
    let mut middlegame = 0;
    let mut endgame = 0;

    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece == EMPTY { continue; }

        let piece_type = get_piece_type(piece);
        let is_white = get_piece_color(piece) == WHITE;

        let bonus_per_move = match piece_type {
            KNIGHT => KNIGHT_MOBILITY_BONUS,
            BISHOP => BISHOP_MOBILITY_BONUS,
            ROOK => ROOK_MOBILITY_BONUS,
            QUEEN => QUEEN_MOBILITY_BONUS,
            _ => continue,
        };

        let moves = count_mobility(board, sq, piece_type, is_white);
        let mg_bonus = moves * bonus_per_move;
        let eg_bonus = moves * (bonus_per_move / 2).max(1);

        if is_white {
            middlegame += mg_bonus;
            endgame += eg_bonus;
        } else {
            middlegame -= mg_bonus;
            endgame -= eg_bonus;
        }
    }

    (middlegame, endgame)
}

/// Evaluate center control
fn evaluate_center_control(board: &Board) -> (i32, i32) {
    let mut middlegame = 0;
    let mut endgame = 0;

    for &sq in &CENTER_SQUARES {
        let piece = board.squares[sq];
        if piece != EMPTY && get_piece_type(piece) == PAWN {
            if get_piece_color(piece) == WHITE {
                middlegame += CENTER_PAWN_BONUS;
                endgame += ENDGAME_CENTER_PAWN_BONUS;
            } else {
                middlegame -= CENTER_PAWN_BONUS;
                endgame -= ENDGAME_CENTER_PAWN_BONUS;
            }
        }
    }

    (middlegame, endgame)
}

fn file_pawn_presence(board: &Board, file: usize) -> (bool, bool) {
    let mut white_pawn = false;
    let mut black_pawn = false;

    for rank in 0..8 {
        match board.squares[rank * 8 + file] {
            WHITE_PAWN => white_pawn = true,
            BLACK_PAWN => black_pawn = true,
            _ => {}
        }
    }

    (white_pawn, black_pawn)
}

fn king_file_range(file: usize) -> std::ops::RangeInclusive<usize> {
    file.saturating_sub(1)..=(file + 1).min(7)
}

fn king_shield_score(board: &Board, king_sq: usize, is_white: bool) -> i32 {
    let file = king_sq % 8;
    let rank = king_sq / 8;
    let mut score = 0;

    for shield_file in king_file_range(file) {
        if is_white {
            if rank < 7 && board.squares[(rank + 1) * 8 + shield_file] == WHITE_PAWN {
                score += KING_SHIELD_BONUS;
            } else if rank < 6 && board.squares[(rank + 2) * 8 + shield_file] == WHITE_PAWN {
                score += KING_ADVANCED_SHIELD_BONUS;
            }
        } else if rank > 0 && board.squares[(rank - 1) * 8 + shield_file] == BLACK_PAWN {
            score += KING_SHIELD_BONUS;
        } else if rank > 1 && board.squares[(rank - 2) * 8 + shield_file] == BLACK_PAWN {
            score += KING_ADVANCED_SHIELD_BONUS;
        }
    }

    score
}

fn king_open_file_penalty(board: &Board, king_sq: usize, is_white: bool) -> i32 {
    let file = king_sq % 8;
    let mut score = 0;

    for scan_file in king_file_range(file) {
        let (white_pawn, black_pawn) = file_pawn_presence(board, scan_file);
        let own_pawn = if is_white { white_pawn } else { black_pawn };
        let any_pawn = white_pawn || black_pawn;

        if !own_pawn {
            score += KING_SEMI_OPEN_FILE_PENALTY;
        }
        if !any_pawn {
            score += KING_OPEN_FILE_PENALTY;
        }
    }

    score
}

fn squares_adjacent_or_same(a: usize, b: usize) -> bool {
    let file_a = a % 8;
    let rank_a = a / 8;
    let file_b = b % 8;
    let rank_b = b / 8;

    file_a.abs_diff(file_b) <= 1 && rank_a.abs_diff(rank_b) <= 1
}

fn ray_attacks_square(board: &Board, from_sq: usize, target_sq: usize, directions: &[(i32, i32)]) -> bool {
    let from_file = (from_sq % 8) as i32;
    let from_rank = (from_sq / 8) as i32;
    let target_file = (target_sq % 8) as i32;
    let target_rank = (target_sq / 8) as i32;

    for &(df, dr) in directions {
        let mut file = from_file + df;
        let mut rank = from_rank + dr;

        while (0..8).contains(&file) && (0..8).contains(&rank) {
            let sq = (rank * 8 + file) as usize;
            if file == target_file && rank == target_rank {
                return true;
            }
            if board.squares[sq] != EMPTY {
                break;
            }
            file += df;
            rank += dr;
        }
    }

    false
}

fn piece_attacks_square(board: &Board, from_sq: usize, target_sq: usize, piece_type: u8, is_white: bool) -> bool {
    let from_file = from_sq % 8;
    let from_rank = from_sq / 8;
    let target_file = target_sq % 8;
    let target_rank = target_sq / 8;
    let file_delta = from_file.abs_diff(target_file);
    let rank_delta = from_rank.abs_diff(target_rank);

    match piece_type {
        PAWN => {
            file_delta == 1
                && if is_white {
                    target_rank == from_rank + 1
                } else {
                    from_rank > 0 && target_rank + 1 == from_rank
                }
        }
        KNIGHT => (file_delta == 1 && rank_delta == 2) || (file_delta == 2 && rank_delta == 1),
        BISHOP => ray_attacks_square(board, from_sq, target_sq, &[(1, 1), (1, -1), (-1, 1), (-1, -1)]),
        ROOK => ray_attacks_square(board, from_sq, target_sq, &[(1, 0), (-1, 0), (0, 1), (0, -1)]),
        QUEEN => ray_attacks_square(
            board,
            from_sq,
            target_sq,
            &[
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ],
        ),
        KING => squares_adjacent_or_same(from_sq, target_sq),
        _ => false,
    }
}

fn ray_attacks_king_zone(
    board: &Board,
    from_sq: usize,
    king_sq: usize,
    directions: &[(i32, i32)],
) -> bool {
    let from_file = (from_sq % 8) as i32;
    let from_rank = (from_sq / 8) as i32;

    for &(df, dr) in directions {
        let mut file = from_file + df;
        let mut rank = from_rank + dr;

        while (0..8).contains(&file) && (0..8).contains(&rank) {
            let sq = (rank * 8 + file) as usize;
            if squares_adjacent_or_same(sq, king_sq) {
                return true;
            }
            if board.squares[sq] != EMPTY {
                break;
            }
            file += df;
            rank += dr;
        }
    }

    false
}

fn attacks_king_zone(board: &Board, from_sq: usize, king_sq: usize, piece_type: u8, is_white: bool) -> bool {
    match piece_type {
        BISHOP => {
            return ray_attacks_king_zone(
                board,
                from_sq,
                king_sq,
                &[(1, 1), (1, -1), (-1, 1), (-1, -1)],
            );
        }
        ROOK => {
            return ray_attacks_king_zone(
                board,
                from_sq,
                king_sq,
                &[(1, 0), (-1, 0), (0, 1), (0, -1)],
            );
        }
        QUEEN => {
            return ray_attacks_king_zone(
                board,
                from_sq,
                king_sq,
                &[
                    (1, 0),
                    (-1, 0),
                    (0, 1),
                    (0, -1),
                    (1, 1),
                    (1, -1),
                    (-1, 1),
                    (-1, -1),
                ],
            );
        }
        _ => {}
    }

    let king_file = king_sq % 8;
    let king_rank = king_sq / 8;

    for target_rank in king_rank.saturating_sub(1)..=(king_rank + 1).min(7) {
        for target_file in king_file.saturating_sub(1)..=(king_file + 1).min(7) {
            let target_sq = target_rank * 8 + target_file;
            if piece_attacks_square(board, from_sq, target_sq, piece_type, is_white) {
                return true;
            }
        }
    }

    false
}

fn king_attack_pressure(board: &Board, king_sq: usize, is_white: bool) -> i32 {
    let enemy_color = if is_white { BLACK } else { WHITE };
    let mut pressure = 0;
    let mut attackers = 0;

    for from_sq in 0..64 {
        let piece = board.squares[from_sq];
        if piece == EMPTY || get_piece_color(piece) != enemy_color {
            continue;
        }

        let piece_type = get_piece_type(piece);
        if piece_type == KING {
            continue;
        }

        if attacks_king_zone(board, from_sq, king_sq, piece_type, !is_white) {
            attackers += 1;
            pressure += KING_ATTACKER_WEIGHTS[piece_type as usize];
        }
    }

    if attackers >= 2 {
        pressure += (attackers - 1) * KING_ATTACKER_PAIR_BONUS;
    }

    if attackers > 0 {
        let missing_shield = (KING_SHIELD_BONUS * 3 - king_shield_score(board, king_sq, is_white)).max(0);
        let open_file_weakness = -king_open_file_penalty(board, king_sq, is_white);
        pressure += missing_shield / 2 + open_file_weakness / 2;
    }

    pressure
}

#[cfg(test)]
fn evaluate_king_safety(board: &Board) -> (i32, i32) {
    evaluate_king_safety_with_kings(board, board.find_king(true), board.find_king(false))
}

fn evaluate_king_safety_with_kings(
    board: &Board,
    white_king_sq: Option<usize>,
    black_king_sq: Option<usize>,
) -> (i32, i32) {
    let mut middlegame = 0;

    if let Some(white_king_sq) = white_king_sq {
        middlegame += king_shield_score(board, white_king_sq, true);
        middlegame += king_open_file_penalty(board, white_king_sq, true);
        middlegame -= king_attack_pressure(board, white_king_sq, true);
    }

    if let Some(black_king_sq) = black_king_sq {
        middlegame -= king_shield_score(board, black_king_sq, false);
        middlegame -= king_open_file_penalty(board, black_king_sq, false);
        middlegame += king_attack_pressure(board, black_king_sq, false);
    }

    let endgame = middlegame / 4;
    (middlegame, endgame)
}

fn square_color(sq: usize) -> usize {
    (sq / 8 + sq % 8) % 2
}

fn is_supported_by_pawn(board: &Board, sq: usize, is_white: bool) -> bool {
    let file = sq % 8;
    let rank = sq / 8;

    if is_white {
        (file > 0 && rank > 0 && board.squares[(rank - 1) * 8 + (file - 1)] == WHITE_PAWN)
            || (file < 7 && rank > 0 && board.squares[(rank - 1) * 8 + (file + 1)] == WHITE_PAWN)
    } else {
        (file > 0 && rank < 7 && board.squares[(rank + 1) * 8 + (file - 1)] == BLACK_PAWN)
            || (file < 7 && rank < 7 && board.squares[(rank + 1) * 8 + (file + 1)] == BLACK_PAWN)
    }
}

fn enemy_pawn_can_challenge_outpost(board: &Board, sq: usize, is_white: bool) -> bool {
    let file = sq % 8;
    let rank = sq / 8;

    for check_file in file.saturating_sub(1)..=(file + 1).min(7) {
        if check_file == file {
            continue;
        }

        if is_white {
            if ((rank + 1)..8).any(|check_rank| board.squares[check_rank * 8 + check_file] == BLACK_PAWN) {
                return true;
            }
        } else if (0..rank).any(|check_rank| board.squares[check_rank * 8 + check_file] == WHITE_PAWN) {
            return true;
        }
    }

    false
}

fn has_clear_line(board: &Board, from: usize, to: usize) -> bool {
    if from == to {
        return false;
    }

    let from_rank = from / 8;
    let from_file = from % 8;
    let to_rank = to / 8;
    let to_file = to % 8;

    let step = if from_rank == to_rank {
        if from < to { 1 } else { -1 }
    } else if from_file == to_file {
        if from < to { 8 } else { -8 }
    } else {
        return false;
    };

    let mut current = from as i32 + step;
    while current != to as i32 {
        if board.squares[current as usize] != EMPTY {
            return false;
        }
        current += step;
    }

    true
}

fn rook_behind_passed_pawn(board: &Board, rook_sq: usize, pawns: &[usize], is_white: bool) -> bool {
    let rook_file = rook_sq % 8;
    let rook_rank = rook_sq / 8;

    pawns.iter().copied().any(|pawn_sq| {
        let pawn_file = pawn_sq % 8;
        let pawn_rank = pawn_sq / 8;
        pawn_file == rook_file
            && is_passed_pawn(board, pawn_file, pawn_rank, is_white)
            && if is_white {
                pawn_rank > rook_rank && has_clear_line(board, rook_sq, pawn_sq)
            } else {
                pawn_rank < rook_rank && has_clear_line(board, rook_sq, pawn_sq)
            }
    })
}

#[derive(Default)]
struct EndgameMaterial {
    white_rooks: usize,
    black_rooks: usize,
    white_knights: usize,
    black_knights: usize,
    white_bishops: Vec<usize>,
    black_bishops: Vec<usize>,
    white_queens: usize,
    black_queens: usize,
    material_balance: i32,
}

fn endgame_material(board: &Board) -> EndgameMaterial {
    let mut material = EndgameMaterial::default();

    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece == EMPTY || get_piece_type(piece) == KING {
            continue;
        }

        let piece_type = get_piece_type(piece);
        let is_white = get_piece_color(piece) == WHITE;
        let value = PIECE_VALUES[piece_type as usize];
        if is_white {
            material.material_balance += value;
        } else {
            material.material_balance -= value;
        }

        match (piece_type, is_white) {
            (ROOK, true) => material.white_rooks += 1,
            (ROOK, false) => material.black_rooks += 1,
            (KNIGHT, true) => material.white_knights += 1,
            (KNIGHT, false) => material.black_knights += 1,
            (BISHOP, true) => material.white_bishops.push(sq),
            (BISHOP, false) => material.black_bishops.push(sq),
            (QUEEN, true) => material.white_queens += 1,
            (QUEEN, false) => material.black_queens += 1,
            _ => {}
        }
    }

    material
}

fn king_activity_score(king_sq: usize) -> i32 {
    let center_squares = [27, 28, 35, 36];
    let distance = center_squares
        .iter()
        .map(|&center| square_distance(king_sq, center))
        .min()
        .unwrap_or(4);

    (4 - distance).max(0) * ENDGAME_ACTIVE_KING_BONUS
}

#[cfg(test)]
fn evaluate_endgame_patterns(board: &Board) -> (i32, i32) {
    evaluate_endgame_patterns_with_kings(board, board.find_king(true), board.find_king(false))
}

fn evaluate_endgame_patterns_with_kings(
    board: &Board,
    white_king_sq: Option<usize>,
    black_king_sq: Option<usize>,
) -> (i32, i32) {
    let material = endgame_material(board);
    let no_queens = material.white_queens == 0 && material.black_queens == 0;
    let white_minor_count = material.white_knights + material.white_bishops.len();
    let black_minor_count = material.black_knights + material.black_bishops.len();
    let pure_rook_endgame = no_queens
        && material.white_rooks == 1
        && material.black_rooks == 1
        && white_minor_count == 0
        && black_minor_count == 0;
    let pure_minor_endgame = no_queens
        && material.white_rooks == 0
        && material.black_rooks == 0
        && white_minor_count > 0
        && black_minor_count > 0;

    let mut endgame = 0;

    if pure_rook_endgame || pure_minor_endgame {
        if let Some(white_king_sq) = white_king_sq {
            endgame += king_activity_score(white_king_sq);
        }
        if let Some(black_king_sq) = black_king_sq {
            endgame -= king_activity_score(black_king_sq);
        }
    }

    let opposite_colored_bishops = pure_minor_endgame
        && material.white_bishops.len() == 1
        && material.black_bishops.len() == 1
        && material.white_knights == 0
        && material.black_knights == 0
        && square_color(material.white_bishops[0]) != square_color(material.black_bishops[0]);

    if opposite_colored_bishops {
        endgame -= material.material_balance / OPPOSITE_BISHOPS_DRAWISH_DIVISOR;
    }

    (0, endgame)
}

#[cfg(test)]
fn evaluate_positional_features(board: &Board, white_pawns: &[usize], black_pawns: &[usize]) -> (i32, i32) {
    evaluate_positional_features_with_kings(
        board,
        white_pawns,
        black_pawns,
        board.find_king(true),
        board.find_king(false),
    )
}

fn evaluate_positional_features_with_kings(
    board: &Board,
    white_pawns: &[usize],
    black_pawns: &[usize],
    white_king_sq: Option<usize>,
    black_king_sq: Option<usize>,
) -> (i32, i32) {
    let mut middlegame = 0;
    let mut endgame = 0;
    let white_pawn_colors = white_pawns.iter().filter(|&&sq| square_color(sq) == 0).count() as i32;
    let black_pawn_colors = black_pawns.iter().filter(|&&sq| square_color(sq) == 0).count() as i32;

    let mut white_rooks = Vec::new();
    let mut black_rooks = Vec::new();
    let mut white_queens = Vec::new();
    let mut black_queens = Vec::new();

    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece == EMPTY {
            continue;
        }

        let piece_type = get_piece_type(piece);
        let is_white = get_piece_color(piece) == WHITE;
        let rank = sq / 8;
        let file = sq % 8;

        match piece_type {
            KNIGHT | BISHOP => {
                if piece_type == KNIGHT && (3..=4).contains(&file) && (3..=4).contains(&rank) {
                    if is_white {
                        middlegame += KNIGHT_CORE_CENTER_BONUS;
                        endgame += KNIGHT_CORE_CENTER_BONUS / 2;
                    } else {
                        middlegame -= KNIGHT_CORE_CENTER_BONUS;
                        endgame -= KNIGHT_CORE_CENTER_BONUS / 2;
                    }
                }

                let advanced = if is_white { rank >= 3 } else { rank <= 4 };
                if advanced
                    && is_supported_by_pawn(board, sq, is_white)
                    && !enemy_pawn_can_challenge_outpost(board, sq, is_white)
                {
                    let bonus = if piece_type == KNIGHT {
                        KNIGHT_OUTPOST_BONUS
                    } else {
                        BISHOP_OUTPOST_BONUS
                    };

                    if is_white {
                        middlegame += bonus;
                        endgame += bonus / 2;
                    } else {
                        middlegame -= bonus;
                        endgame -= bonus / 2;
                    }
                }

                if (2..=5).contains(&file) {
                    let space_bonus = SPACE_MINOR_BONUS;
                    if is_white && rank >= 3 {
                        middlegame += space_bonus;
                        endgame += space_bonus / 2;
                    } else if !is_white && rank <= 4 {
                        middlegame -= space_bonus;
                        endgame -= space_bonus / 2;
                    }
                }
                if piece_type == BISHOP {
                    let same_color_pawns = if is_white {
                        let same_color_is_light = square_color(sq) == 0;
                        if same_color_is_light {
                            white_pawn_colors
                        } else {
                            white_pawns.len() as i32 - white_pawn_colors
                        }
                    } else {
                        let same_color_is_light = square_color(sq) == 0;
                        if same_color_is_light {
                            black_pawn_colors
                        } else {
                            black_pawns.len() as i32 - black_pawn_colors
                        }
                    };

                    let penalty = same_color_pawns * BAD_BISHOP_PAWN_PENALTY;
                    if is_white {
                        middlegame += penalty;
                        endgame += penalty / 2;
                    } else {
                        middlegame -= penalty;
                        endgame -= penalty / 2;
                    }
                }
            }
            ROOK => {
                if is_white {
                    white_rooks.push(sq);
                    if rook_behind_passed_pawn(board, sq, white_pawns, true) {
                        middlegame += ROOK_BEHIND_PASSER_MG_BONUS;
                        endgame += ROOK_BEHIND_PASSER_EG_BONUS;
                    }
                    if rank >= 3 && (3..=4).contains(&file) {
                        middlegame += SPACE_PAWN_BONUS;
                    }
                } else {
                    black_rooks.push(sq);
                    if rook_behind_passed_pawn(board, sq, black_pawns, false) {
                        middlegame -= ROOK_BEHIND_PASSER_MG_BONUS;
                        endgame -= ROOK_BEHIND_PASSER_EG_BONUS;
                    }
                    if rank <= 4 && (3..=4).contains(&file) {
                        middlegame -= SPACE_PAWN_BONUS;
                    }
                }
            }
            QUEEN => {
                if is_white {
                    white_queens.push(sq);
                } else {
                    black_queens.push(sq);
                }
            }
            PAWN => {
                if is_white && rank >= 3 && (2..=5).contains(&file) {
                    middlegame += SPACE_PAWN_BONUS;
                } else if !is_white && rank <= 4 && (2..=5).contains(&file) {
                    middlegame -= SPACE_PAWN_BONUS;
                }
            }
            _ => {}
        }
    }

    for &queen_sq in &white_queens {
        for &rook_sq in &white_rooks {
            if has_clear_line(board, queen_sq, rook_sq) {
                middlegame += QUEEN_ROOK_BATTERY_BONUS;
                endgame += QUEEN_ROOK_BATTERY_BONUS / 2;
            }
        }
    }

    for &queen_sq in &black_queens {
        for &rook_sq in &black_rooks {
            if has_clear_line(board, queen_sq, rook_sq) {
                middlegame -= QUEEN_ROOK_BATTERY_BONUS;
                endgame -= QUEEN_ROOK_BATTERY_BONUS / 2;
            }
        }
    }

    if white_rooks.len() >= 2 {
        for i in 0..white_rooks.len() {
            for j in (i + 1)..white_rooks.len() {
                if has_clear_line(board, white_rooks[i], white_rooks[j]) {
                    middlegame += CONNECTED_ROOKS_BONUS;
                    endgame += CONNECTED_ROOKS_BONUS;
                }
            }
        }
    }

    if black_rooks.len() >= 2 {
        for i in 0..black_rooks.len() {
            for j in (i + 1)..black_rooks.len() {
                if has_clear_line(board, black_rooks[i], black_rooks[j]) {
                    middlegame -= CONNECTED_ROOKS_BONUS;
                    endgame -= CONNECTED_ROOKS_BONUS;
                }
            }
        }
    }

    let (endgame_patterns_mg, endgame_patterns_eg) =
        evaluate_endgame_patterns_with_kings(board, white_king_sq, black_king_sq);
    middlegame += endgame_patterns_mg;
    endgame += endgame_patterns_eg;

    (middlegame, endgame)
}

// ============================================================================
// MAIN EVALUATION FUNCTION
// ============================================================================

/// Evaluate the position from white's perspective (positive = white is better)
pub fn evaluate_breakdown(board: &Board) -> EvalBreakdown {
    let mut breakdown = EvalBreakdown::default();
    let phase = game_phase(board);
    let (white_pawns, black_pawns) = get_pawn_positions(board);
    let white_king = board.find_king(true);
    let black_king = board.find_king(false);
    breakdown.phase = phase;

    // Material and piece-square tables
    for sq in 0..64 {
        let piece = board.squares[sq];
        if piece == EMPTY { continue; }

        let piece_type = get_piece_type(piece);
        let is_white = get_piece_color(piece) == WHITE;

        let material_value = PIECE_VALUES[piece_type as usize];
        let (mg_pst, eg_pst) = get_pst_values(piece_type, sq, is_white);

        if is_white {
            breakdown.material_pst.middlegame += material_value + mg_pst;
            breakdown.material_pst.endgame += material_value + eg_pst;
        } else {
            breakdown.material_pst.middlegame -= material_value + mg_pst;
            breakdown.material_pst.endgame -= material_value + eg_pst;
        }
    }

    // Pawn structure
    let (mg_pawns, eg_pawns) =
        evaluate_pawn_structure_with_kings(board, &white_pawns, &black_pawns, white_king, black_king);
    breakdown.pawns = EvalTerm { middlegame: mg_pawns, endgame: eg_pawns };

    // Piece activity
    let (mg_pieces, eg_pieces) = evaluate_pieces(board, &white_pawns, &black_pawns);
    breakdown.pieces = EvalTerm { middlegame: mg_pieces, endgame: eg_pieces };

    // Mobility
    let (mg_mobility, eg_mobility) = evaluate_mobility(board);
    breakdown.mobility = EvalTerm { middlegame: mg_mobility, endgame: eg_mobility };

    // Center control
    let (mg_center, eg_center) = evaluate_center_control(board);
    breakdown.center = EvalTerm { middlegame: mg_center, endgame: eg_center };

    // King safety
    let (mg_king_safety, eg_king_safety) =
        evaluate_king_safety_with_kings(board, white_king, black_king);
    breakdown.king_safety = EvalTerm { middlegame: mg_king_safety, endgame: eg_king_safety };

    // Positional features
    let (mg_positional, eg_positional) =
        evaluate_positional_features_with_kings(board, &white_pawns, &black_pawns, white_king, black_king);
    breakdown.positional = EvalTerm { middlegame: mg_positional, endgame: eg_positional };

    breakdown
}

pub fn evaluate(board: &Board) -> i32 {
    evaluate_breakdown(board).side_to_move_score(board)
}

/// Evaluate a move for move ordering (captures, promotions)
pub fn evaluate_move(board: &Board, mv: &crate::board::Move) -> i32 {
    let mut score = 0;

    // Captures - MVV-LVA (Most Valuable Victim - Least Valuable Attacker)
    let victim = board.squares[mv.to_sq];
    if victim != EMPTY {
        let victim_value = PIECE_VALUES[get_piece_type(victim) as usize];
        let attacker = board.squares[mv.from_sq];
        let attacker_value = PIECE_VALUES[get_piece_type(attacker) as usize];
        score += 10 * victim_value - attacker_value;
    }

    // Promotions
    if mv.promotion != 0 {
        score += PIECE_VALUES[mv.promotion as usize];
    }

    score
}

fn capture_value(board: &Board, mv: &Move) -> i32 {
    if mv.is_en_passant {
        PIECE_VALUES[PAWN as usize]
    } else {
        let victim = board.squares[mv.to_sq];
        if victim == EMPTY {
            0
        } else {
            PIECE_VALUES[get_piece_type(victim) as usize]
        }
    }
}

fn promotion_gain(mv: &Move) -> i32 {
    if mv.promotion != 0 {
        PIECE_VALUES[mv.promotion as usize] - PIECE_VALUES[PAWN as usize]
    } else {
        0
    }
}

fn least_valuable_attacker(board: &Board, target_sq: usize, move_generator: &MoveGenerator) -> Option<Move> {
    move_generator.generate_legal_moves(board)
        .into_iter()
        .filter(|mv| mv.to_sq == target_sq)
        .min_by_key(|mv| {
            let attacker = board.squares[mv.from_sq];
            PIECE_VALUES[get_piece_type(attacker) as usize]
        })
}

fn see_rec(board: &mut Board, target_sq: usize, move_generator: &MoveGenerator) -> i32 {
    let Some(mv) = least_valuable_attacker(board, target_sq, move_generator) else {
        return 0;
    };

    let gain = capture_value(board, &mv) + promotion_gain(&mv);
    let undo = board.make_move(&mv);
    let response = see_rec(board, target_sq, move_generator);
    board.unmake_move(&mv, &undo);

    (gain - response).max(0)
}

/// Static Exchange Evaluation for a move.
/// Positive values indicate the move wins material, negative values lose material.
pub fn static_exchange_eval(board: &Board, mv: &Move, move_generator: &MoveGenerator) -> i32 {
    let initial_gain = capture_value(board, mv) + promotion_gain(mv);
    if initial_gain == 0 {
        return 0;
    }

    let mut board_after = board.clone();
    board_after.make_move(mv);
    initial_gain - see_rec(&mut board_after, mv.to_sq, move_generator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::parse_square;

    fn parse_uci_move(board: &Board, move_generator: &MoveGenerator, uci: &str) -> Move {
        let from_sq = parse_square(&uci[0..2]).expect("valid source square");
        let to_sq = parse_square(&uci[2..4]).expect("valid target square");

        move_generator.generate_legal_moves(board)
            .into_iter()
            .find(|mv| mv.from_sq == from_sq && mv.to_sq == to_sq)
            .expect("move should be legal")
    }

    #[test]
    fn see_is_positive_for_winning_capture() {
        let board = Board::from_fen("4k3/8/8/8/8/8/4q3/4R1K1 w - - 0 1").expect("valid FEN");
        let move_generator = MoveGenerator::new();
        let mv = parse_uci_move(&board, &move_generator, "e1e2");

        assert_eq!(static_exchange_eval(&board, &mv, &move_generator), 900);
    }

    #[test]
    fn see_is_negative_for_losing_capture() {
        let board = Board::from_fen("4r1k1/8/8/4p3/8/8/4Q3/6K1 w - - 0 1").expect("valid FEN");
        let move_generator = MoveGenerator::new();
        let mv = parse_uci_move(&board, &move_generator, "e2e5");

        assert_eq!(static_exchange_eval(&board, &mv, &move_generator), -800);
    }

    #[test]
    fn game_phase_drops_in_endgame_positions() {
        let opening = Board::new();
        let endgame = Board::from_fen("8/8/8/3k4/8/4K3/8/8 w - - 0 1").expect("valid FEN");

        assert!(game_phase(&opening) > game_phase(&endgame));
        assert_eq!(game_phase(&endgame), 0);
    }

    #[test]
    fn blend_by_phase_prefers_endgame_score_when_phase_is_low() {
        let mostly_middlegame = blend_by_phase(120, -40, TOTAL_PHASE);
        let pure_endgame = blend_by_phase(120, -40, 0);

        assert_eq!(mostly_middlegame, 120);
        assert_eq!(pure_endgame, -40);
    }

    #[test]
    fn king_safety_rewards_pawn_shield() {
        let sheltered = Board::from_fen("6k1/8/8/8/8/8/5PPP/6K1 w - - 0 1").expect("valid FEN");
        let exposed = Board::from_fen("6k1/8/8/8/8/8/8/6K1 w - - 0 1").expect("valid FEN");

        let (sheltered_mg, _) = evaluate_king_safety(&sheltered);
        let (exposed_mg, _) = evaluate_king_safety(&exposed);

        assert!(sheltered_mg > exposed_mg);
    }

    #[test]
    fn king_safety_penalizes_open_files_near_king() {
        let blocked = Board::from_fen("6k1/8/8/8/8/8/6PP/6K1 w - - 0 1").expect("valid FEN");
        let open = Board::from_fen("6k1/8/8/8/8/8/8/6K1 w - - 0 1").expect("valid FEN");

        let (blocked_mg, _) = evaluate_king_safety(&blocked);
        let (open_mg, _) = evaluate_king_safety(&open);

        assert!(blocked_mg > open_mg);
    }

    #[test]
    fn king_safety_rewards_attackers_near_enemy_king() {
        let quiet = Board::from_fen("6k1/6pp/8/8/8/Q7/8/R5K1 w - - 0 1").expect("valid FEN");
        let attacking = Board::from_fen("6k1/6pp/8/8/8/2Q3R1/8/6K1 w - - 0 1").expect("valid FEN");

        let (quiet_mg, _) = evaluate_king_safety(&quiet);
        let (attacking_mg, _) = evaluate_king_safety(&attacking);

        assert!(attacking_mg > quiet_mg);
    }

    #[test]
    fn king_safety_amplifies_pressure_against_weak_shelter() {
        let sheltered = Board::from_fen("6k1/6pp/8/8/8/2Q5/8/6K1 w - - 0 1").expect("valid FEN");
        let exposed = Board::from_fen("6k1/8/8/8/8/2Q5/8/6K1 w - - 0 1").expect("valid FEN");

        let (sheltered_mg, _) = evaluate_king_safety(&sheltered);
        let (exposed_mg, _) = evaluate_king_safety(&exposed);

        assert!(exposed_mg > sheltered_mg);
    }

    #[test]
    fn king_zone_attack_detects_only_adjacent_ring_targets() {
        let attacking = Board::from_fen("6k1/8/8/8/8/2Q5/8/6K1 w - - 0 1").expect("valid FEN");
        let quiet = Board::from_fen("6k1/8/8/8/Q7/8/8/6K1 w - - 0 1").expect("valid FEN");
        let black_king = attacking.find_king(false).expect("black king");

        assert!(attacks_king_zone(&attacking, 18, black_king, QUEEN, true));
        assert!(!attacks_king_zone(&quiet, 24, black_king, QUEEN, true));
    }

    fn slow_attacks_king_zone(
        board: &Board,
        from_sq: usize,
        king_sq: usize,
        piece_type: u8,
        is_white: bool,
    ) -> bool {
        let king_file = king_sq % 8;
        let king_rank = king_sq / 8;

        for file in king_file.saturating_sub(1)..=(king_file + 1).min(7) {
            for rank in king_rank.saturating_sub(1)..=(king_rank + 1).min(7) {
                let target_sq = rank * 8 + file;
                if piece_attacks_square(board, from_sq, target_sq, piece_type, is_white) {
                    return true;
                }
            }
        }

        false
    }

    #[test]
    fn sliding_king_zone_fast_path_matches_target_scan() {
        let cases = [
            ("6k1/8/8/8/8/8/8/6RK w - - 0 1", "g1", ROOK, true),
            ("6k1/8/8/6P1/8/8/8/6RK w - - 0 1", "g1", ROOK, false),
            ("6k1/6P1/8/8/8/8/8/6RK w - - 0 1", "g1", ROOK, true),
            ("6k1/8/8/8/2B5/8/8/6K1 w - - 0 1", "c4", BISHOP, true),
            ("6k1/8/4P3/8/2B5/8/8/6K1 w - - 0 1", "c4", BISHOP, false),
            ("6k1/8/8/8/8/6Q1/8/6K1 w - - 0 1", "g3", QUEEN, true),
        ];

        for (fen, from, piece_type, expected) in cases {
            let board = Board::from_fen(fen).expect("valid FEN");
            let from_sq = parse_square(from).expect("valid square");
            let black_king = board.find_king(false).expect("black king");
            let fast = attacks_king_zone(&board, from_sq, black_king, piece_type, true);
            let slow = slow_attacks_king_zone(&board, from_sq, black_king, piece_type, true);

            assert_eq!(fast, slow, "fast path must match target scan for {fen}");
            assert_eq!(fast, expected, "unexpected attack result for {fen}");
        }
    }

    #[test]
    fn pawn_islands_are_penalized() {
        let connected = Board::from_fen("6k1/8/8/8/8/8/PPP5/6K1 w - - 0 1").expect("valid FEN");
        let fragmented = Board::from_fen("6k1/8/8/8/8/8/P1P1P3/6K1 w - - 0 1").expect("valid FEN");

        let (connected_white, connected_black) = get_pawn_positions(&connected);
        let (fragmented_white, fragmented_black) = get_pawn_positions(&fragmented);
        let (connected_mg, _) = evaluate_pawn_structure(&connected, &connected_white, &connected_black);
        let (fragmented_mg, _) = evaluate_pawn_structure(&fragmented, &fragmented_white, &fragmented_black);

        assert!(connected_mg > fragmented_mg);
    }

    #[test]
    fn backward_pawn_is_penalized() {
        let backward = Board::from_fen("6k1/8/8/2p1p3/8/3P4/8/6K1 w - - 0 1").expect("valid FEN");
        let supported = Board::from_fen("6k1/8/8/2p1p3/8/2PP4/8/6K1 w - - 0 1").expect("valid FEN");

        let (backward_white, backward_black) = get_pawn_positions(&backward);
        let (supported_white, supported_black) = get_pawn_positions(&supported);
        let (backward_mg, _) = evaluate_pawn_structure(&backward, &backward_white, &backward_black);
        let (supported_mg, _) = evaluate_pawn_structure(&supported, &supported_white, &supported_black);

        assert!(supported_mg > backward_mg);
    }

    #[test]
    fn white_backward_support_must_come_from_behind() {
        let supporting_pawn = parse_square("c3").expect("valid square");
        let advanced_pawn = parse_square("c5").expect("valid square");

        assert!(has_adjacent_pawn_support(&[supporting_pawn], 3, 3, true));
        assert!(!has_adjacent_pawn_support(&[advanced_pawn], 3, 3, true));
    }

    #[test]
    fn black_backward_support_must_come_from_behind() {
        let supporting_pawn = parse_square("f6").expect("valid square");
        let advanced_pawn = parse_square("f4").expect("valid square");

        assert!(has_adjacent_pawn_support(&[supporting_pawn], 4, 4, false));
        assert!(!has_adjacent_pawn_support(&[advanced_pawn], 4, 4, false));
    }

    #[test]
    fn candidate_passer_gets_bonus() {
        let candidate = Board::from_fen("6k1/8/3p4/8/3P4/2P1P3/8/6K1 w - - 0 1").expect("valid FEN");
        let contested = Board::from_fen("6k1/8/3p4/2p5/3P4/2P1P3/8/6K1 w - - 0 1").expect("valid FEN");

        let (candidate_white, candidate_black) = get_pawn_positions(&candidate);
        let (contested_white, contested_black) = get_pawn_positions(&contested);
        let (candidate_mg, _) = evaluate_pawn_structure(&candidate, &candidate_white, &candidate_black);
        let (contested_mg, _) = evaluate_pawn_structure(&contested, &contested_white, &contested_black);

        assert!(candidate_mg > contested_mg);
    }

    #[test]
    fn passed_pawn_blocker_reduces_bonus() {
        let clear = Board::from_fen("7k/8/4P3/8/8/8/8/6K1 w - - 0 1").expect("valid FEN");
        let blocked = Board::from_fen("7k/4n3/4P3/8/8/8/8/6K1 w - - 0 1").expect("valid FEN");

        let (clear_white, clear_black) = get_pawn_positions(&clear);
        let (blocked_white, blocked_black) = get_pawn_positions(&blocked);
        let (clear_mg, clear_eg) = evaluate_pawn_structure(&clear, &clear_white, &clear_black);
        let (blocked_mg, blocked_eg) = evaluate_pawn_structure(&blocked, &blocked_white, &blocked_black);

        assert!(clear_mg > blocked_mg);
        assert!(clear_eg > blocked_eg);
    }

    #[test]
    fn passed_pawn_king_race_affects_endgame_score() {
        let enemy_far = Board::from_fen("7k/8/4P3/4K3/8/8/8/8 w - - 0 1").expect("valid FEN");
        let enemy_near = Board::from_fen("8/3k4/4P3/4K3/8/8/8/8 w - - 0 1").expect("valid FEN");

        let (far_white, far_black) = get_pawn_positions(&enemy_far);
        let (near_white, near_black) = get_pawn_positions(&enemy_near);
        let (_, far_eg) = evaluate_pawn_structure(&enemy_far, &far_white, &far_black);
        let (_, near_eg) = evaluate_pawn_structure(&enemy_near, &near_white, &near_black);

        assert!(far_eg > near_eg);
    }

    #[test]
    fn supported_passed_pawn_gets_extra_endgame_bonus() {
        let unsupported = Board::from_fen("7k/8/4P3/8/8/8/8/6K1 w - - 0 1").expect("valid FEN");
        let supported = Board::from_fen("7k/8/4P3/3P4/8/8/8/6K1 w - - 0 1").expect("valid FEN");

        let (unsupported_white, unsupported_black) = get_pawn_positions(&unsupported);
        let (supported_white, supported_black) = get_pawn_positions(&supported);
        let (_, unsupported_eg) = evaluate_pawn_structure(&unsupported, &unsupported_white, &unsupported_black);
        let (_, supported_eg) = evaluate_pawn_structure(&supported, &supported_white, &supported_black);

        assert!(supported_eg > unsupported_eg);
    }

    #[test]
    fn outpost_piece_gets_bonus() {
        let outpost = Board::from_fen("6k1/8/8/3N4/2P5/8/8/6K1 w - - 0 1").expect("valid FEN");
        let unsupported = Board::from_fen("6k1/8/8/3N4/8/8/8/6K1 w - - 0 1").expect("valid FEN");

        let (outpost_white, outpost_black) = get_pawn_positions(&outpost);
        let (unsupported_white, unsupported_black) = get_pawn_positions(&unsupported);
        let (outpost_mg, _) = evaluate_positional_features(&outpost, &outpost_white, &outpost_black);
        let (unsupported_mg, _) = evaluate_positional_features(&unsupported, &unsupported_white, &unsupported_black);

        assert!(outpost_mg > unsupported_mg);
    }

    #[test]
    fn bad_bishop_is_penalized_by_own_pawns_on_same_color() {
        let bad_bishop = Board::from_fen("6k1/8/8/8/8/P1P1P1P1/8/2B3K1 w - - 0 1").expect("valid FEN");
        let good_bishop = Board::from_fen("6k1/8/8/8/8/1P1P1P1P/8/2B3K1 w - - 0 1").expect("valid FEN");

        let (bad_white, bad_black) = get_pawn_positions(&bad_bishop);
        let (good_white, good_black) = get_pawn_positions(&good_bishop);
        let (bad_mg, _) = evaluate_positional_features(&bad_bishop, &bad_white, &bad_black);
        let (good_mg, _) = evaluate_positional_features(&good_bishop, &good_white, &good_black);

        assert!(good_mg > bad_mg);
    }

    #[test]
    fn connected_rooks_get_bonus() {
        let connected = Board::from_fen("6k1/8/8/8/8/8/8/R2R2K1 w - - 0 1").expect("valid FEN");
        let split = Board::from_fen("6k1/8/8/8/8/8/7R/R5K1 w - - 0 1").expect("valid FEN");

        let (connected_white, connected_black) = get_pawn_positions(&connected);
        let (split_white, split_black) = get_pawn_positions(&split);
        let (connected_mg, _) = evaluate_positional_features(&connected, &connected_white, &connected_black);
        let (split_mg, _) = evaluate_positional_features(&split, &split_white, &split_black);

        assert!(connected_mg > split_mg);
    }

    #[test]
    fn rook_file_bonus_distinguishes_open_semi_open_and_blocked_files() {
        let open = Board::from_fen("6k1/8/8/8/8/8/8/R5K1 w - - 0 1").expect("valid FEN");
        let semi_open = Board::from_fen("6k1/p7/8/8/8/8/8/R5K1 w - - 0 1").expect("valid FEN");
        let blocked = Board::from_fen("6k1/8/8/8/8/8/P7/R5K1 w - - 0 1").expect("valid FEN");

        let (open_white, open_black) = get_pawn_positions(&open);
        let (semi_white, semi_black) = get_pawn_positions(&semi_open);
        let (blocked_white, blocked_black) = get_pawn_positions(&blocked);
        let (open_mg, _) = evaluate_pieces(&open, &open_white, &open_black);
        let (semi_mg, _) = evaluate_pieces(&semi_open, &semi_white, &semi_black);
        let (blocked_mg, _) = evaluate_pieces(&blocked, &blocked_white, &blocked_black);

        assert!(open_mg > semi_mg);
        assert!(semi_mg > blocked_mg);
    }

    #[test]
    fn queen_rook_battery_gets_bonus() {
        let battery = Board::from_fen("6k1/8/8/8/Q6R/8/8/6K1 w - - 0 1").expect("valid FEN");
        let split = Board::from_fen("6k1/8/8/7R/Q7/8/8/6K1 w - - 0 1").expect("valid FEN");

        let (battery_white, battery_black) = get_pawn_positions(&battery);
        let (split_white, split_black) = get_pawn_positions(&split);
        let (battery_mg, _) = evaluate_positional_features(&battery, &battery_white, &battery_black);
        let (split_mg, _) = evaluate_positional_features(&split, &split_white, &split_black);

        assert!(battery_mg > split_mg);
    }

    #[test]
    fn rook_behind_passed_pawn_gets_endgame_bonus() {
        let behind = Board::from_fen("7k/8/4P3/8/8/8/8/4R1K1 w - - 0 1").expect("valid FEN");
        let side = Board::from_fen("7k/8/4P3/8/8/8/8/R5K1 w - - 0 1").expect("valid FEN");

        let (behind_white, behind_black) = get_pawn_positions(&behind);
        let (side_white, side_black) = get_pawn_positions(&side);
        let (_, behind_eg) = evaluate_positional_features(&behind, &behind_white, &behind_black);
        let (_, side_eg) = evaluate_positional_features(&side, &side_white, &side_black);

        assert!(behind_eg > side_eg);
    }

    #[test]
    fn core_center_knight_gets_positional_bonus() {
        let core = Board::from_fen("6k1/8/8/8/3N4/8/8/6K1 w - - 0 1").expect("valid FEN");
        let shoulder = Board::from_fen("6k1/8/8/8/2N5/8/8/6K1 w - - 0 1").expect("valid FEN");

        let (core_white, core_black) = get_pawn_positions(&core);
        let (shoulder_white, shoulder_black) = get_pawn_positions(&shoulder);
        let (core_mg, _) = evaluate_positional_features(&core, &core_white, &core_black);
        let (shoulder_mg, _) = evaluate_positional_features(&shoulder, &shoulder_white, &shoulder_black);

        assert!(core_mg > shoulder_mg);
    }

    #[test]
    fn rook_endgame_rewards_active_king() {
        let active = Board::from_fen("6k1/8/8/8/4K3/8/8/R5r1 w - - 0 1").expect("valid FEN");
        let passive = Board::from_fen("6k1/8/8/8/8/8/8/R3K1r1 w - - 0 1").expect("valid FEN");

        let (_, active_eg) = evaluate_endgame_patterns(&active);
        let (_, passive_eg) = evaluate_endgame_patterns(&passive);

        assert!(active_eg > passive_eg);
    }

    #[test]
    fn minor_piece_endgame_rewards_active_king() {
        let active = Board::from_fen("6k1/8/8/8/4K3/8/8/2N2n2 w - - 0 1").expect("valid FEN");
        let passive = Board::from_fen("6k1/8/8/8/8/8/8/2N1Kn2 w - - 0 1").expect("valid FEN");

        let (_, active_eg) = evaluate_endgame_patterns(&active);
        let (_, passive_eg) = evaluate_endgame_patterns(&passive);

        assert!(active_eg > passive_eg);
    }

    #[test]
    fn opposite_colored_bishops_reduce_material_edge() {
        let same_color = Board::from_fen("6k1/8/8/8/8/8/2b1B1P1/6K1 w - - 0 1").expect("valid FEN");
        let opposite_color = Board::from_fen("6k1/8/8/8/8/8/4B1P1/2b3K1 w - - 0 1").expect("valid FEN");

        let (_, same_color_eg) = evaluate_endgame_patterns(&same_color);
        let (_, opposite_color_eg) = evaluate_endgame_patterns(&opposite_color);

        assert!(same_color_eg > opposite_color_eg);
    }

    #[test]
    fn evaluate_breakdown_matches_total_score() {
        let board = Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1")
            .expect("valid FEN");

        let breakdown = evaluate_breakdown(&board);

        assert_eq!(breakdown.side_to_move_score(&board), evaluate(&board));
        assert_eq!(breakdown.blended_score(), blend_by_phase(breakdown.middlegame_total(), breakdown.endgame_total(), breakdown.phase));
    }
}
