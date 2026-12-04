use std::env;
use std::process;

use opus_chess::board::{Board, Move};
use opus_chess::evaluation::evaluate_breakdown;
use opus_chess::move_generator::MoveGenerator;

fn parse_uci_move(board: &Board, move_generator: &MoveGenerator, uci: &str) -> Result<Move, String> {
    move_generator
        .generate_legal_moves(board)
        .into_iter()
        .find(|mv| mv.to_uci() == uci)
        .ok_or_else(|| format!("illegal move in position: {uci}"))
}

fn apply_moves(moves: &[String]) -> Result<Board, String> {
    let move_generator = MoveGenerator::new();
    let mut board = Board::new();

    for uci in moves {
        let mv = parse_uci_move(&board, &move_generator, uci)?;
        board.make_move(&mv);
    }

    Ok(board)
}

fn main() {
    let mut moves: Vec<String> = Vec::new();

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--moves" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --moves");
                    process::exit(2);
                };
                moves = value
                    .split_whitespace()
                    .map(|part| part.to_string())
                    .collect();
            }
            other => {
                eprintln!("unknown argument: {other}");
                process::exit(2);
            }
        }
    }

    let board = apply_moves(&moves).unwrap_or_else(|err| {
        eprintln!("{err}");
        process::exit(2);
    });

    let breakdown = evaluate_breakdown(&board);
    let stm_score = breakdown.side_to_move_score(&board);

    println!("phase={}", breakdown.phase);
    println!("stm_score={stm_score}");
    println!(
        "material_pst mg={} eg={}",
        breakdown.material_pst.middlegame, breakdown.material_pst.endgame
    );
    println!("pawns mg={} eg={}", breakdown.pawns.middlegame, breakdown.pawns.endgame);
    println!("pieces mg={} eg={}", breakdown.pieces.middlegame, breakdown.pieces.endgame);
    println!(
        "mobility mg={} eg={}",
        breakdown.mobility.middlegame, breakdown.mobility.endgame
    );
    println!("center mg={} eg={}", breakdown.center.middlegame, breakdown.center.endgame);
    println!(
        "king_safety mg={} eg={}",
        breakdown.king_safety.middlegame, breakdown.king_safety.endgame
    );
    println!(
        "positional mg={} eg={}",
        breakdown.positional.middlegame, breakdown.positional.endgame
    );
}
