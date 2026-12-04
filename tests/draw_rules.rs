use opus_chess::board::{Board, Move};
use opus_chess::move_generator::MoveGenerator;
use opus_chess::types::parse_square;

fn parse_uci_move(board: &Board, move_generator: &MoveGenerator, uci: &str) -> Move {
    let from_sq = parse_square(&uci[0..2]).expect("valid source square");
    let to_sq = parse_square(&uci[2..4]).expect("valid target square");
    let promotion = uci.chars().nth(4).map(|c| match c {
        'q' | 'Q' => 5,
        'r' | 'R' => 4,
        'b' | 'B' => 3,
        'n' | 'N' => 2,
        _ => 0,
    }).unwrap_or(0);

    move_generator.generate_legal_moves(board)
        .into_iter()
        .find(|mv| mv.from_sq == from_sq && mv.to_sq == to_sq && mv.promotion == promotion)
        .expect("move should be legal in position")
}

#[test]
fn threefold_repetition_is_detected_after_repeating_position() {
    let move_generator = MoveGenerator::new();
    let mut board = Board::new();
    let sequence = ["g1f3", "g8f6", "f3g1", "f6g8"];

    for _ in 0..2 {
        for uci in sequence {
            let mv = parse_uci_move(&board, &move_generator, uci);
            board.make_move(&mv);
        }
    }

    assert!(board.is_repetition(), "board should detect threefold repetition");
    assert_eq!(board.repetition_count(), 3);
}

#[test]
fn fifty_move_rule_triggers_at_one_hundred_halfmoves() {
    let board = Board::from_fen("8/8/8/8/8/8/8/K6k w - - 100 1").expect("valid FEN");
    assert!(board.is_fifty_moves(), "position should be drawable by fifty-move rule");
}

#[test]
fn quiet_move_increments_halfmove_clock_to_fifty_move_draw() {
    let move_generator = MoveGenerator::new();
    let mut board = Board::from_fen("8/8/8/8/8/8/7k/K7 w - - 99 1").expect("valid FEN");

    let mv = parse_uci_move(&board, &move_generator, "a1b1");
    board.make_move(&mv);

    assert!(board.is_fifty_moves(), "quiet move should advance halfmove clock to draw threshold");
}

#[test]
fn stalemate_is_detected_as_draw() {
    let move_generator = MoveGenerator::new();
    let board = Board::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").expect("valid FEN");

    assert!(move_generator.is_stalemate(&board), "position should be stalemate");
    assert!(move_generator.is_draw(&board), "stalemate should be a draw");
}

#[test]
fn same_color_bishops_without_pawns_are_insufficient_material() {
    let board = Board::from_fen("6k1/8/8/8/8/8/2b1B3/6K1 w - - 0 1").expect("valid FEN");

    assert!(
        board.has_insufficient_material(),
        "king and same-color bishops only should be treated as insufficient material"
    );
}
