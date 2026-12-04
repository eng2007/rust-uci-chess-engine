use opus_chess::board::Board;
use opus_chess::move_generator::MoveGenerator;

fn perft(board: &mut Board, generator: &MoveGenerator, depth: usize) -> u64 {
    if depth == 0 {
        return 1;
    }

    let moves = generator.generate_legal_moves(board);
    if depth == 1 {
        return moves.len() as u64;
    }

    let mut nodes = 0;
    for mv in moves {
        let undo = board.make_move(&mv);
        nodes += perft(board, generator, depth - 1);
        board.unmake_move(&mv, &undo);
    }

    nodes
}

#[test]
fn start_position_perft_regression() {
    let mut board = Board::new();
    let generator = MoveGenerator::new();

    assert_eq!(perft(&mut board, &generator, 1), 20);
    assert_eq!(perft(&mut board, &generator, 2), 400);
    assert_eq!(perft(&mut board, &generator, 3), 8902);
}

#[test]
fn kiwipete_perft_regression() {
    let mut board = Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1")
        .expect("valid FEN");
    let generator = MoveGenerator::new();

    assert_eq!(perft(&mut board, &generator, 1), 48);
    assert_eq!(perft(&mut board, &generator, 2), 2039);
    assert_eq!(perft(&mut board, &generator, 3), 97862);
}

#[test]
fn make_unmake_restores_position() {
    let mut board = Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1")
        .expect("valid FEN");
    let generator = MoveGenerator::new();
    let original_fen = board.to_fen();
    let original_history_len = board.position_history.len();

    for mv in generator.generate_legal_moves(&board) {
        let undo = board.make_move(&mv);
        board.unmake_move(&mv, &undo);
        assert_eq!(board.to_fen(), original_fen);
        assert_eq!(board.position_history.len(), original_history_len);
    }
}
