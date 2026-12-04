//! OpusChess - Move Generator Module
//!
//! This module handles the generation of legal chess moves, including
//! all special moves (castling, en passant, pawn promotion).

use crate::types::*;
use crate::board::{Board, Move};
use crate::bitboard::{KNIGHT_ATTACKS, KING_ATTACKS, PAWN_ATTACKS, rook_attacks, bishop_attacks};

/// Direction offsets for sliding pieces
const ROOK_DIRECTIONS: [i32; 4] = [8, -8, -1, 1];
const BISHOP_DIRECTIONS: [i32; 4] = [7, 9, -7, -9];
const QUEEN_DIRECTIONS: [i32; 8] = [8, -8, -1, 1, 7, 9, -7, -9];
const KING_DIRECTIONS: [i32; 8] = [8, -8, -1, 1, 7, 9, -7, -9];
const KNIGHT_OFFSETS: [i32; 8] = [17, 15, 10, 6, -6, -10, -15, -17];

/// Move generator for chess positions
pub struct MoveGenerator;

impl MoveGenerator {
    /// Create a new move generator
    pub fn new() -> Self {
        MoveGenerator
    }

    /// Generate all legal moves for the current position
    pub fn generate_legal_moves(&self, board: &Board) -> Vec<Move> {
        let pseudo_legal = self.generate_pseudo_legal_moves(board);
        let mut legal_moves = Vec::with_capacity(pseudo_legal.len());
        let mut scratch_board = board.clone();

        for mv in pseudo_legal {
            if self.is_legal(&mut scratch_board, &mv) {
                legal_moves.push(mv);
            }
        }

        legal_moves
    }

    /// Check whether the current position has at least one legal move.
    pub fn has_legal_move(&self, board: &Board) -> bool {
        let mut scratch_board = board.clone();
        self.generate_pseudo_legal_moves(board)
            .into_iter()
            .any(|mv| self.is_legal(&mut scratch_board, &mv))
    }

    /// Generate legal captures, en passant captures, and promotions.
    pub fn generate_legal_tactical_moves(&self, board: &Board) -> Vec<Move> {
        let pseudo_legal = self.generate_pseudo_legal_tactical_moves(board);
        let mut legal_moves = Vec::with_capacity(pseudo_legal.len());
        let mut scratch_board = board.clone();

        for mv in pseudo_legal {
            if self.is_legal(&mut scratch_board, &mv) {
                legal_moves.push(mv);
            }
        }

        legal_moves
    }

    /// Generate all pseudo-legal moves (may leave king in check)
    pub fn generate_pseudo_legal_moves(&self, board: &Board) -> Vec<Move> {
        let mut moves = Vec::with_capacity(64);
        let color = if board.white_to_move { WHITE } else { BLACK };

        for sq in 0..64 {
            let piece = board.squares[sq];
            if piece == EMPTY || get_piece_color(piece) != color {
                continue;
            }

            let piece_type = get_piece_type(piece);

            match piece_type {
                PAWN => self.generate_pawn_moves(board, sq, &mut moves),
                KNIGHT => self.generate_knight_moves(board, sq, &mut moves),
                BISHOP => self.generate_sliding_moves(board, sq, &BISHOP_DIRECTIONS, &mut moves),
                ROOK => self.generate_sliding_moves(board, sq, &ROOK_DIRECTIONS, &mut moves),
                QUEEN => self.generate_sliding_moves(board, sq, &QUEEN_DIRECTIONS, &mut moves),
                KING => self.generate_king_moves(board, sq, &mut moves),
                _ => {}
            }
        }

        moves
    }

    /// Generate pseudo-legal tactical moves for quiescence search.
    pub fn generate_pseudo_legal_tactical_moves(&self, board: &Board) -> Vec<Move> {
        let mut moves = Vec::with_capacity(32);
        let color = if board.white_to_move { WHITE } else { BLACK };

        for sq in 0..64 {
            let piece = board.squares[sq];
            if piece == EMPTY || get_piece_color(piece) != color {
                continue;
            }

            let piece_type = get_piece_type(piece);

            match piece_type {
                PAWN => self.generate_pawn_tactical_moves(board, sq, &mut moves),
                KNIGHT => self.generate_knight_tactical_moves(board, sq, &mut moves),
                BISHOP => self.generate_sliding_tactical_moves(board, sq, &BISHOP_DIRECTIONS, &mut moves),
                ROOK => self.generate_sliding_tactical_moves(board, sq, &ROOK_DIRECTIONS, &mut moves),
                QUEEN => self.generate_sliding_tactical_moves(board, sq, &QUEEN_DIRECTIONS, &mut moves),
                KING => self.generate_king_tactical_moves(board, sq, &mut moves),
                _ => {}
            }
        }

        moves
    }

    /// Generate pawn moves from the given square
    fn generate_pawn_moves(&self, board: &Board, sq: usize, moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);
        let is_white_pawn = color == WHITE;

        let direction: i32 = if is_white_pawn { 8 } else { -8 };
        let start_rank = if is_white_pawn { 1 } else { 6 };
        let promo_rank = if is_white_pawn { 7 } else { 0 };

        let file = sq % 8;
        let rank = sq / 8;

        // Single push
        let to_sq = (sq as i32 + direction) as usize;
        if to_sq < 64 && board.squares[to_sq] == EMPTY {
            if to_sq / 8 == promo_rank {
                // Promotion
                for promo in [QUEEN, ROOK, BISHOP, KNIGHT] {
                    moves.push(Move::with_promotion(sq, to_sq, promo));
                }
            } else {
                moves.push(Move::new(sq, to_sq));

                // Double push from starting rank
                if rank == start_rank {
                    let to_sq2 = (sq as i32 + 2 * direction) as usize;
                    if to_sq2 < 64 && board.squares[to_sq2] == EMPTY {
                        moves.push(Move::new(sq, to_sq2));
                    }
                }
            }
        }

        // Captures
        let capture_offsets = [direction - 1, direction + 1];
        for offset in capture_offsets {
            let to_sq_i32 = sq as i32 + offset;
            if to_sq_i32 < 0 || to_sq_i32 >= 64 {
                continue;
            }
            let to_sq = to_sq_i32 as usize;
            let to_file = to_sq % 8;

            // Check if move wraps around the board
            if (to_file as i32 - file as i32).abs() != 1 {
                continue;
            }

            let target = board.squares[to_sq];

            // Regular capture
            if target != EMPTY && get_piece_color(target) != color {
                if to_sq / 8 == promo_rank {
                    for promo in [QUEEN, ROOK, BISHOP, KNIGHT] {
                        moves.push(Move::with_promotion(sq, to_sq, promo));
                    }
                } else {
                    moves.push(Move::new(sq, to_sq));
                }
            }

            // En passant capture
            if board.en_passant_square >= 0 && to_sq == board.en_passant_square as usize {
                moves.push(Move::en_passant(sq, to_sq));
            }
        }
    }

    fn generate_pawn_tactical_moves(&self, board: &Board, sq: usize, moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);
        let is_white_pawn = color == WHITE;

        let direction: i32 = if is_white_pawn { 8 } else { -8 };
        let promo_rank = if is_white_pawn { 7 } else { 0 };

        let file = sq % 8;

        let push_sq_i32 = sq as i32 + direction;
        if push_sq_i32 >= 0 && push_sq_i32 < 64 {
            let push_sq = push_sq_i32 as usize;
            if board.squares[push_sq] == EMPTY && push_sq / 8 == promo_rank {
                for promo in [QUEEN, ROOK, BISHOP, KNIGHT] {
                    moves.push(Move::with_promotion(sq, push_sq, promo));
                }
            }
        }

        let capture_offsets = [direction - 1, direction + 1];
        for offset in capture_offsets {
            let to_sq_i32 = sq as i32 + offset;
            if to_sq_i32 < 0 || to_sq_i32 >= 64 {
                continue;
            }
            let to_sq = to_sq_i32 as usize;
            let to_file = to_sq % 8;

            if (to_file as i32 - file as i32).abs() != 1 {
                continue;
            }

            let target = board.squares[to_sq];
            if target != EMPTY && get_piece_color(target) != color {
                if to_sq / 8 == promo_rank {
                    for promo in [QUEEN, ROOK, BISHOP, KNIGHT] {
                        moves.push(Move::with_promotion(sq, to_sq, promo));
                    }
                } else {
                    moves.push(Move::new(sq, to_sq));
                }
            }

            if board.en_passant_square >= 0 && to_sq == board.en_passant_square as usize {
                moves.push(Move::en_passant(sq, to_sq));
            }
        }
    }

    /// Generate knight moves from the given square
    fn generate_knight_moves(&self, board: &Board, sq: usize, moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);
        let file = sq % 8;
        let rank = sq / 8;

        for &offset in &KNIGHT_OFFSETS {
            let to_sq_i32 = sq as i32 + offset;
            if to_sq_i32 < 0 || to_sq_i32 >= 64 {
                continue;
            }
            let to_sq = to_sq_i32 as usize;
            let to_file = to_sq % 8;
            let to_rank = to_sq / 8;

            // Check for wraparound
            if (to_file as i32 - file as i32).abs() > 2
               || (to_rank as i32 - rank as i32).abs() > 2 {
                continue;
            }

            let target = board.squares[to_sq];
            if target == EMPTY || get_piece_color(target) != color {
                moves.push(Move::new(sq, to_sq));
            }
        }
    }

    fn generate_knight_tactical_moves(&self, board: &Board, sq: usize, moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);
        let file = sq % 8;
        let rank = sq / 8;

        for &offset in &KNIGHT_OFFSETS {
            let to_sq_i32 = sq as i32 + offset;
            if to_sq_i32 < 0 || to_sq_i32 >= 64 {
                continue;
            }
            let to_sq = to_sq_i32 as usize;
            let to_file = to_sq % 8;
            let to_rank = to_sq / 8;

            if (to_file as i32 - file as i32).abs() > 2
                || (to_rank as i32 - rank as i32).abs() > 2
            {
                continue;
            }

            let target = board.squares[to_sq];
            if target != EMPTY && get_piece_color(target) != color {
                moves.push(Move::new(sq, to_sq));
            }
        }
    }

    /// Generate moves for sliding pieces (bishop, rook, queen)
    fn generate_sliding_moves(&self, board: &Board, sq: usize, directions: &[i32], moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);

        for &direction in directions {
            let mut current_sq = sq;
            loop {
                let current_file = current_sq % 8;
                let next_sq_i32 = current_sq as i32 + direction;

                if next_sq_i32 < 0 || next_sq_i32 >= 64 {
                    break;
                }
                let next_sq = next_sq_i32 as usize;
                let next_file = next_sq % 8;

                // Check for wraparound
                let file_diff = (next_file as i32 - current_file as i32).abs();
                if direction == -1 || direction == 1 {
                    if file_diff != 1 {
                        break;
                    }
                } else if direction == 7 || direction == -9 {
                    if next_file as i32 != current_file as i32 - 1 {
                        break;
                    }
                } else if direction == 9 || direction == -7 {
                    if next_file as i32 != current_file as i32 + 1 {
                        break;
                    }
                }

                let target = board.squares[next_sq];

                if target == EMPTY {
                    moves.push(Move::new(sq, next_sq));
                } else if get_piece_color(target) != color {
                    moves.push(Move::new(sq, next_sq));
                    break;
                } else {
                    break;
                }

                current_sq = next_sq;
            }
        }
    }

    fn generate_sliding_tactical_moves(&self, board: &Board, sq: usize, directions: &[i32], moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);

        for &direction in directions {
            let mut current_sq = sq;
            loop {
                let current_file = current_sq % 8;
                let next_sq_i32 = current_sq as i32 + direction;

                if next_sq_i32 < 0 || next_sq_i32 >= 64 {
                    break;
                }
                let next_sq = next_sq_i32 as usize;
                let next_file = next_sq % 8;

                let file_diff = (next_file as i32 - current_file as i32).abs();
                if direction == -1 || direction == 1 {
                    if file_diff != 1 {
                        break;
                    }
                } else if direction == 7 || direction == -9 {
                    if next_file as i32 != current_file as i32 - 1 {
                        break;
                    }
                } else if direction == 9 || direction == -7 {
                    if next_file as i32 != current_file as i32 + 1 {
                        break;
                    }
                }

                let target = board.squares[next_sq];
                if target == EMPTY {
                    current_sq = next_sq;
                    continue;
                }

                if get_piece_color(target) != color {
                    moves.push(Move::new(sq, next_sq));
                }
                break;
            }
        }
    }

    /// Generate king moves from the given square, including castling
    fn generate_king_moves(&self, board: &Board, sq: usize, moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);
        let file = sq % 8;

        // Normal king moves
        for &direction in &KING_DIRECTIONS {
            let to_sq_i32 = sq as i32 + direction;
            if to_sq_i32 < 0 || to_sq_i32 >= 64 {
                continue;
            }
            let to_sq = to_sq_i32 as usize;
            let to_file = to_sq % 8;

            // Check for wraparound
            if (to_file as i32 - file as i32).abs() > 1 {
                continue;
            }

            let target = board.squares[to_sq];
            if target == EMPTY || get_piece_color(target) != color {
                moves.push(Move::new(sq, to_sq));
            }
        }

        // Castling
        let is_white_king = color == WHITE;
        let enemy_is_white = !is_white_king;

        if !self.is_square_attacked(board, sq, enemy_is_white) {
            if is_white_king {
                // Kingside castling (O-O) - white
                if (board.castling_rights & CASTLE_WK) != 0
                    && board.squares[5] == EMPTY
                    && board.squares[6] == EMPTY
                    && !self.is_square_attacked(board, 5, false)
                    && !self.is_square_attacked(board, 6, false)
                {
                    moves.push(Move::castling(sq, 6));
                }

                // Queenside castling (O-O-O) - white
                if (board.castling_rights & CASTLE_WQ) != 0
                    && board.squares[1] == EMPTY
                    && board.squares[2] == EMPTY
                    && board.squares[3] == EMPTY
                    && !self.is_square_attacked(board, 2, false)
                    && !self.is_square_attacked(board, 3, false)
                {
                    moves.push(Move::castling(sq, 2));
                }
            } else {
                // Kingside castling (O-O) - black
                if (board.castling_rights & CASTLE_BK) != 0
                    && board.squares[61] == EMPTY
                    && board.squares[62] == EMPTY
                    && !self.is_square_attacked(board, 61, true)
                    && !self.is_square_attacked(board, 62, true)
                {
                    moves.push(Move::castling(sq, 62));
                }

                // Queenside castling (O-O-O) - black
                if (board.castling_rights & CASTLE_BQ) != 0
                    && board.squares[57] == EMPTY
                    && board.squares[58] == EMPTY
                    && board.squares[59] == EMPTY
                    && !self.is_square_attacked(board, 58, true)
                    && !self.is_square_attacked(board, 59, true)
                {
                    moves.push(Move::castling(sq, 58));
                }
            }
        }
    }

    fn generate_king_tactical_moves(&self, board: &Board, sq: usize, moves: &mut Vec<Move>) {
        let color = get_piece_color(board.squares[sq]);
        let file = sq % 8;

        for &direction in &KING_DIRECTIONS {
            let to_sq_i32 = sq as i32 + direction;
            if to_sq_i32 < 0 || to_sq_i32 >= 64 {
                continue;
            }
            let to_sq = to_sq_i32 as usize;
            let to_file = to_sq % 8;

            if (to_file as i32 - file as i32).abs() > 1 {
                continue;
            }

            let target = board.squares[to_sq];
            if target != EMPTY && get_piece_color(target) != color {
                moves.push(Move::new(sq, to_sq));
            }
        }
    }

    /// Check if a square is attacked by the specified color (bitboard version)
    pub fn is_square_attacked(&self, board: &Board, sq: usize, by_white: bool) -> bool {
        let occupied = board.get_occupied();

        // Get attacker pieces
        let (pawns, knights, bishops, rooks, queens, kings) = if by_white {
            (
                board.bb_pawns & board.bb_white,
                board.bb_knights & board.bb_white,
                board.bb_bishops & board.bb_white,
                board.bb_rooks & board.bb_white,
                board.bb_queens & board.bb_white,
                board.bb_kings & board.bb_white,
            )
        } else {
            (
                board.bb_pawns & board.bb_black,
                board.bb_knights & board.bb_black,
                board.bb_bishops & board.bb_black,
                board.bb_rooks & board.bb_black,
                board.bb_queens & board.bb_black,
                board.bb_kings & board.bb_black,
            )
        };

        // Check pawn attacks (check from defender's perspective to find attackers)
        let pawn_attack_mask = if by_white {
            PAWN_ATTACKS[1][sq]  // Black pawn attack pattern to find white pawn attackers
        } else {
            PAWN_ATTACKS[0][sq]  // White pawn attack pattern to find black pawn attackers
        };
        if pawn_attack_mask & pawns != 0 {
            return true;
        }

        // Check knight attacks
        if KNIGHT_ATTACKS[sq] & knights != 0 {
            return true;
        }

        // Check king attacks
        if KING_ATTACKS[sq] & kings != 0 {
            return true;
        }

        // Check bishop/queen diagonal attacks
        let bishop_attack = bishop_attacks(sq, occupied);
        if bishop_attack & (bishops | queens) != 0 {
            return true;
        }

        // Check rook/queen straight attacks
        let rook_attack = rook_attacks(sq, occupied);
        if rook_attack & (rooks | queens) != 0 {
            return true;
        }

        false
    }

    /// Check if a move is legal (doesn't leave own king in check)
    fn is_legal(&self, scratch_board: &mut Board, mv: &Move) -> bool {
        let mut isolated_board: Board;
        let board = if mv.is_castling || mv.is_en_passant {
            isolated_board = scratch_board.clone();
            &mut isolated_board
        } else {
            scratch_board
        };
        let undo = board.make_move(mv);

        let legal = self.is_legal_after_move(board);

        board.unmake_move(mv, &undo);

        legal
    }

    /// Check whether the side that just moved left its own king safe.
    pub fn is_legal_after_move(&self, board: &Board) -> bool {
        let moved_side_is_white = !board.white_to_move;
        let king_sq = board.find_king(moved_side_is_white);
        let in_check = match king_sq {
            Some(sq) => self.is_square_attacked(board, sq, board.white_to_move),
            None => true,
        };

        !in_check
    }

    /// Check if the current side's king is in check
    pub fn is_in_check(&self, board: &Board) -> bool {
        match board.find_king(board.white_to_move) {
            Some(king_sq) => self.is_square_attacked(board, king_sq, !board.white_to_move),
            None => false,
        }
    }

    /// Check if the current position is checkmate
    pub fn is_checkmate(&self, board: &Board) -> bool {
        if !self.is_in_check(board) {
            return false;
        }
        self.generate_legal_moves(board).is_empty()
    }

    /// Check if the current position is stalemate
    pub fn is_stalemate(&self, board: &Board) -> bool {
        if self.is_in_check(board) {
            return false;
        }
        self.generate_legal_moves(board).is_empty()
    }

    /// Check if the position is a draw
    pub fn is_draw(&self, board: &Board) -> bool {
        if self.is_stalemate(board) {
            return true;
        }
        if board.is_fifty_moves() {
            return true;
        }
        if board.is_repetition() {
            return true;
        }
        if board.has_insufficient_material() {
            return true;
        }
        false
    }
}

impl Default for MoveGenerator {
    fn default() -> Self {
        MoveGenerator::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted_tactical_uci(generator: &MoveGenerator, board: &Board) -> (Vec<String>, Vec<String>) {
        let mut filtered = generator
            .generate_legal_moves(board)
            .into_iter()
            .filter(|mv| board.squares[mv.to_sq] != EMPTY || mv.is_en_passant || mv.promotion != 0)
            .map(|mv| mv.to_uci())
            .collect::<Vec<_>>();
        let mut direct = generator
            .generate_legal_tactical_moves(board)
            .into_iter()
            .map(|mv| mv.to_uci())
            .collect::<Vec<_>>();

        filtered.sort();
        direct.sort();
        (filtered, direct)
    }

    #[test]
    fn tactical_generator_matches_filtered_legal_moves() {
        let generator = MoveGenerator::new();
        let positions = [
            Board::new(),
            Board::from_fen("4k3/P7/8/8/8/8/8/4K3 w - - 0 1").expect("promotion FEN"),
            Board::from_fen("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").expect("en passant FEN"),
            Board::from_fen("k3r3/8/8/8/8/5p2/4B3/4K3 w - - 0 1").expect("pinned piece FEN"),
        ];

        for board in positions {
            let (filtered, direct) = sorted_tactical_uci(&generator, &board);
            assert_eq!(direct, filtered, "tactical generator must match filtered legal moves for {}", board.to_fen());
        }
    }

    #[test]
    fn has_legal_move_matches_full_generation_for_terminal_and_nonterminal_positions() {
        let generator = MoveGenerator::new();
        let stalemate = Board::from_fen("7k/5Q2/7K/8/8/8/8/8 b - - 0 1").expect("stalemate FEN");
        let legal_move = Board::from_fen("k7/8/8/8/8/8/8/K7 w - - 0 1").expect("legal-move FEN");

        for board in [stalemate, legal_move] {
            assert_eq!(
                generator.has_legal_move(&board),
                !generator.generate_legal_moves(&board).is_empty(),
                "existence check must match full legal generation for {}",
                board.to_fen(),
            );
        }
    }

    #[test]
    fn special_moves_do_not_leak_into_reused_scratch_board() {
        let generator = MoveGenerator::new();
        let positions = [
            Board::from_fen("4k3/8/8/8/8/8/8/4K3 w K - 0 1").expect("stale castling FEN"),
            Board::from_fen("4k3/8/8/4P3/8/8/8/4K3 w - d6 0 1").expect("stale en-passant FEN"),
        ];

        for board in positions {
            let mv = generator
                .generate_pseudo_legal_moves(&board)
                .into_iter()
                .find(|mv| mv.is_castling || mv.is_en_passant)
                .expect("special move from stale metadata");
            let mut scratch_board = board.clone();
            let original = scratch_board.to_fen();

            generator.is_legal(&mut scratch_board, &mv);

            assert_eq!(scratch_board.to_fen(), original, "scratch board must be restored after {}", mv.to_uci());
        }
    }
}
