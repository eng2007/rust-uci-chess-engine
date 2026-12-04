use std::collections::HashMap;
use std::env;
use std::process;

use opus_chess::board::{Board, Move};
use opus_chess::evaluation::evaluate;
use opus_chess::move_generator::MoveGenerator;
use opus_chess::parallel_search::ParallelSearchEngine;
use opus_chess::search::{RootMoveTrace, SearchEngine};
use opus_chess::search_core::{SelectivityTraceKind, ZobristHash};
use opus_chess::types::EMPTY;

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DiagnosticBackend {
    Single,
    Uci,
}

struct BackendSearchResult {
    best_move: Option<Move>,
    score: i32,
    nodes: u64,
    tt_cutoffs: u64,
    null_move_cutoffs: u64,
    futility_prunes: u64,
    lmr_reductions: u64,
    lmr_researches: u64,
    hashfull: usize,
    pv: Vec<Move>,
    root_trace: Vec<RootMoveTrace>,
}

fn search_with_uci_backend(
    board: &Board,
    depth: i32,
    hash_mb: usize,
    threads: usize,
    use_tt: bool,
    use_null: bool,
    use_lmr: bool,
) -> BackendSearchResult {
    let mut engine = ParallelSearchEngine::new(hash_mb, threads);
    engine.use_tt = use_tt;
    engine.use_null_move = use_null;
    engine.use_lmr = use_lmr;

    let (best_move, score) =
        engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(board, depth, None);

    BackendSearchResult {
        best_move,
        score,
        nodes: engine.nodes_searched,
        tt_cutoffs: engine.tt_cutoffs,
        null_move_cutoffs: engine.null_move_cutoffs,
        futility_prunes: engine.futility_prunes,
        lmr_reductions: engine.lmr_reductions,
        lmr_researches: engine.lmr_researches,
        hashfull: engine.hashfull(),
        pv: engine.pv.clone(),
        root_trace: engine.root_trace.clone(),
    }
}

fn print_root_static_trace(
    board: &Board,
    traces: &[RootMoveTrace],
    trace_depth: Option<i32>,
    root_static_margin: i32,
) {
    let move_generator = MoveGenerator::new();
    let mut root_static = HashMap::new();
    for mv in move_generator.generate_legal_moves(board) {
        let is_capture = board.squares[mv.to_sq] != EMPTY || mv.is_en_passant;
        let is_quiet = !is_capture && mv.promotion == 0;
        let mut child = board.clone();
        child.make_move(&mv);
        let static_root_score = -evaluate(&child);
        root_static.insert(mv.to_uci(), (static_root_score, is_quiet, is_capture));
    }

    for trace in traces {
        if trace_depth.is_some_and(|depth| trace.depth != depth) {
            continue;
        }

        let key = trace.mv.to_uci();
        let (static_root_score, is_quiet, is_capture) =
            root_static.get(&key).copied().unwrap_or((0, false, false));
        let static_margin = static_root_score - trace.alpha_before;
        let is_alpha_tie = trace.score == trace.alpha_before;
        let would_verify =
            is_alpha_tie && is_quiet && trace.index > 0 && static_margin >= root_static_margin;

        println!(
            "root_static_trace depth={} index={} move={} score_cp={} alpha_before={} beta={} static_root_cp={} static_margin={} is_alpha_tie={} is_quiet={} is_capture={} would_verify={}",
            trace.depth,
            trace.index,
            key,
            trace.score,
            trace.alpha_before,
            trace.beta,
            static_root_score,
            static_margin,
            is_alpha_tie,
            is_quiet,
            is_capture,
            would_verify
        );
    }
}

fn main() {
    let mut depth = 8i32;
    let mut hash_mb = 64usize;
    let mut backend = DiagnosticBackend::Single;
    let mut threads = 1usize;
    let mut use_tt = true;
    let mut use_null = true;
    let mut use_lmr = true;
    let mut use_futility = true;
    let mut sweep = false;
    let mut root_trace = false;
    let mut root_static_trace = false;
    let mut root_static_margin = 15i32;
    let mut trace_depth: Option<i32> = None;
    let mut verify_root: Option<usize> = None;
    let mut verify_root_state = "inherited".to_string();
    let mut verify_root_id: Option<usize> = None;
    let mut rerank_root_id: Option<usize> = None;
    let mut rerank_root_id_margin: Option<i32> = None;
    let mut trace_child_tt_stores: Vec<String> = Vec::new();
    let mut trace_line_tt_stores: Vec<(String, Vec<String>)> = Vec::new();
    let mut root_scores: Option<usize> = None;
    let mut selectivity_trace: Option<usize> = None;
    let mut selectivity_trace_kind: Option<SelectivityTraceKind> = None;
    let mut selectivity_trace_min_depth = 0i32;
    let mut selectivity_trace_min_ply = 0usize;
    let mut moves: Vec<String> = Vec::new();

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--depth" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --depth");
                    process::exit(2);
                };
                depth = value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid depth: {value}");
                    process::exit(2);
                });
            }
            "--hash" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --hash");
                    process::exit(2);
                };
                hash_mb = value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid hash size: {value}");
                    process::exit(2);
                });
            }
            "--backend" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --backend");
                    process::exit(2);
                };
                backend = match value.as_str() {
                    "single" => DiagnosticBackend::Single,
                    "uci" | "parallel" => DiagnosticBackend::Uci,
                    other => {
                        eprintln!("invalid backend: {other}; expected single or uci");
                        process::exit(2);
                    }
                };
            }
            "--uci-backend" => {
                backend = DiagnosticBackend::Uci;
            }
            "--threads" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --threads");
                    process::exit(2);
                };
                threads = value
                    .parse::<usize>()
                    .unwrap_or_else(|_| {
                        eprintln!("invalid thread count: {value}");
                        process::exit(2);
                    })
                    .max(1);
            }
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
            "--no-tt" => use_tt = false,
            "--no-null" => use_null = false,
            "--no-lmr" => use_lmr = false,
            "--no-futility" => use_futility = false,
            "--sweep" => sweep = true,
            "--root-trace" => root_trace = true,
            "--root-static-trace" => root_static_trace = true,
            "--root-static-margin" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --root-static-margin");
                    process::exit(2);
                };
                root_static_margin = value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid root static margin: {value}");
                    process::exit(2);
                });
            }
            "--trace-depth" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --trace-depth");
                    process::exit(2);
                };
                trace_depth = Some(value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid trace depth: {value}");
                    process::exit(2);
                }));
            }
            "--verify-root" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --verify-root");
                    process::exit(2);
                };
                verify_root = Some(value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid root verification count: {value}");
                    process::exit(2);
                }));
            }
            "--verify-root-state" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --verify-root-state");
                    process::exit(2);
                };
                verify_root_state = value;
            }
            "--verify-root-id" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --verify-root-id");
                    process::exit(2);
                };
                verify_root_id = Some(value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid root ID verification count: {value}");
                    process::exit(2);
                }));
            }
            "--rerank-root-id" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --rerank-root-id");
                    process::exit(2);
                };
                rerank_root_id = Some(value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid root ID rerank count: {value}");
                    process::exit(2);
                }));
            }
            "--rerank-root-id-margin" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --rerank-root-id-margin");
                    process::exit(2);
                };
                rerank_root_id_margin = Some(value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid root ID rerank margin: {value}");
                    process::exit(2);
                }));
            }
            "--trace-child-tt-stores" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --trace-child-tt-stores");
                    process::exit(2);
                };
                trace_child_tt_stores = value
                    .split_whitespace()
                    .map(|part| part.to_string())
                    .collect();
            }
            "--trace-line-tt-stores" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --trace-line-tt-stores");
                    process::exit(2);
                };
                trace_line_tt_stores = value
                    .split(';')
                    .filter_map(|entry| {
                        let entry = entry.trim();
                        if entry.is_empty() {
                            return None;
                        }
                        Some(entry)
                    })
                    .map(|entry| {
                        let Some((label, line)) = entry.split_once('=') else {
                            eprintln!("invalid trace line entry: {entry}");
                            process::exit(2);
                        };
                        let moves = line
                            .split_whitespace()
                            .map(|part| part.to_string())
                            .collect::<Vec<_>>();
                        if moves.is_empty() {
                            eprintln!("empty trace line entry: {entry}");
                            process::exit(2);
                        }
                        (label.trim().to_string(), moves)
                    })
                    .collect();
            }
            "--root-scores" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --root-scores");
                    process::exit(2);
                };
                root_scores = Some(value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid root score count: {value}");
                    process::exit(2);
                }));
            }
            "--selectivity-trace" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --selectivity-trace");
                    process::exit(2);
                };
                selectivity_trace = Some(value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid selectivity trace count: {value}");
                    process::exit(2);
                }));
            }
            "--selectivity-trace-kind" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --selectivity-trace-kind");
                    process::exit(2);
                };
                selectivity_trace_kind = match value.as_str() {
                    "all" => None,
                    "futility" => Some(SelectivityTraceKind::FutilityPrune),
                    "lmr" => Some(SelectivityTraceKind::LmrReduction),
                    other => {
                        eprintln!("invalid selectivity trace kind: {other}");
                        process::exit(2);
                    }
                };
            }
            "--selectivity-trace-min-depth" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --selectivity-trace-min-depth");
                    process::exit(2);
                };
                selectivity_trace_min_depth = value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid selectivity trace min depth: {value}");
                    process::exit(2);
                });
            }
            "--selectivity-trace-min-ply" => {
                let Some(value) = args.next() else {
                    eprintln!("missing value for --selectivity-trace-min-ply");
                    process::exit(2);
                };
                selectivity_trace_min_ply = value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid selectivity trace min ply: {value}");
                    process::exit(2);
                });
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

    if backend == DiagnosticBackend::Uci {
        let single_backend_only = verify_root.is_some()
            || verify_root_id.is_some()
            || rerank_root_id.is_some()
            || root_scores.is_some()
            || selectivity_trace.is_some()
            || !trace_child_tt_stores.is_empty()
            || !trace_line_tt_stores.is_empty();

        if single_backend_only {
            eprintln!(
                "--backend uci only supports plain search, --sweep, --root-trace, and --root-static-trace"
            );
            process::exit(2);
        }

        if !use_futility {
            eprintln!(
                "--backend uci does not support --no-futility; UCI always enables futility pruning"
            );
            process::exit(2);
        }
    }

    if !trace_child_tt_stores.is_empty() || !trace_line_tt_stores.is_empty() {
        let move_generator = MoveGenerator::new();
        let zobrist = ZobristHash::new();
        let mut targets = Vec::new();

        for uci in &trace_child_tt_stores {
            let mv = parse_uci_move(&board, &move_generator, uci).unwrap_or_else(|err| {
                eprintln!("{err}");
                process::exit(2);
            });
            let mut child_board = board.clone();
            child_board.make_move(&mv);
            targets.push((uci.clone(), zobrist.hash_position(&child_board)));
        }

        for (label, line) in &trace_line_tt_stores {
            let mut target_board = board.clone();
            for uci in line {
                let mv = parse_uci_move(&target_board, &move_generator, uci).unwrap_or_else(|err| {
                    eprintln!("{label}: {err}");
                    process::exit(2);
                });
                target_board.make_move(&mv);
            }
            targets.push((label.clone(), zobrist.hash_position(&target_board)));
        }

        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;
        engine.diagnostic_trace_tt_stores(targets);

        let (best_move, score) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let diagnostics = engine.diagnostics();
        println!("depth={depth}");
        println!(
            "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_lmr_reductions={} searched_lmr_researches={} searched_qnodes={} searched_qcheck_nodes={} searched_qevasion_moves={} searched_qcapture_moves={} searched_hashfull={}",
            best_move.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            score,
            diagnostics.nodes,
            diagnostics.tt_cutoffs,
            diagnostics.null_move_cutoffs,
            diagnostics.futility_prunes,
            diagnostics.lmr_reductions,
            diagnostics.lmr_researches,
            diagnostics.quiescence_nodes,
            diagnostics.quiescence_check_nodes,
            diagnostics.quiescence_evasion_moves,
            diagnostics.quiescence_capture_moves,
            diagnostics.hashfull
        );

        for trace in &engine.tt_store_trace {
            let flag = match trace.flag {
                0 => "EXACT",
                1 => "ALPHA",
                2 => "BETA",
                _ => "UNKNOWN",
            };
            println!(
                "tt_store label={} hash={} depth={} ply={} is_root={} score_cp={} flag={} original_alpha={} final_alpha={} beta={} best_move={}",
                trace.label,
                trace.hash_key,
                trace.depth,
                trace.ply,
                trace.is_root,
                trace.score,
                flag,
                trace.original_alpha,
                trace.final_alpha,
                trace.beta,
                trace.best_move.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string())
            );
        }
    } else if let Some(limit) = rerank_root_id {
        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;

        let (searched_best, searched_score) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let searched_diag = engine.diagnostics();
        let root_order = engine.diagnostic_root_ordering(&board, limit);
        println!("depth={depth}");
        println!("root_id_rerank_count={limit}");
        println!(
            "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
            searched_best.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            searched_score,
            searched_diag.nodes,
            searched_diag.tt_cutoffs,
            searched_diag.null_move_cutoffs,
            searched_diag.futility_prunes,
            searched_diag.hashfull
        );
        println!(
            "root_order={}",
            root_order.iter().map(|mv| mv.to_uci()).collect::<Vec<_>>().join(",")
        );

        if let Some(max_margin) = rerank_root_id_margin {
            let mut depth_scores = engine
                .root_trace
                .iter()
                .filter(|trace| trace.depth == depth)
                .map(|trace| trace.score)
                .collect::<Vec<_>>();
            depth_scores.sort_by(|a, b| b.cmp(a));
            depth_scores.dedup();
            let margin = match depth_scores.as_slice() {
                [best, second, ..] => best - second,
                [_best] => 0,
                [] => i32::MAX,
            };
            println!("root_id_rerank_margin={margin}");

            if margin > max_margin {
                println!("rerank_skipped=true rerank_margin_limit={max_margin}");
                return;
            }
            println!("rerank_skipped=false rerank_margin_limit={max_margin}");
        }

        let mut reranked_best = None;
        let mut reranked_score = i32::MIN;
        let mut rerank_nodes = 0u64;

        for (index, mv) in root_order.iter().enumerate() {
            let mut child_board = board.clone();
            child_board.make_move(mv);

            let mut child_engine = SearchEngine::new(hash_mb);
            child_engine.use_tt = use_tt;
            child_engine.use_null_move = use_null;
            child_engine.use_lmr = use_lmr;
            child_engine.use_futility_pruning = use_futility;
            child_engine.collect_quiescence_diagnostics = true;

            let child_depth = (depth - 1).max(0);
            let (_child_best, child_score) =
                child_engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&child_board, child_depth, None);
            let diagnostics = child_engine.diagnostics();
            let pv = child_engine
                .pv
                .iter()
                .map(|m| m.to_uci())
                .collect::<Vec<_>>()
                .join(" ");
            let root_score = -child_score;
            rerank_nodes += diagnostics.nodes;

            if root_score > reranked_score {
                reranked_score = root_score;
                reranked_best = Some(*mv);
            }

            println!(
                "root_id_rerank[{}]={} score_cp={} child_nodes={} child_tt_cutoffs={} child_null_cutoffs={} child_futility_prunes={} child_hashfull={} child_pv={}",
                index,
                mv.to_uci(),
                root_score,
                diagnostics.nodes,
                diagnostics.tt_cutoffs,
                diagnostics.null_move_cutoffs,
                diagnostics.futility_prunes,
                diagnostics.hashfull,
                pv
            );
        }

        println!(
            "reranked_bestmove={} reranked_score_cp={} rerank_child_nodes={}",
            reranked_best.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            reranked_score,
            rerank_nodes
        );
    } else if let Some(limit) = verify_root_id {
        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;

        let (searched_best, searched_score) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let searched_diag = engine.diagnostics();
        let root_order = engine.diagnostic_root_ordering(&board, limit);
        println!("depth={depth}");
        println!("root_id_verification_count={limit}");
        println!(
            "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
            searched_best.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            searched_score,
            searched_diag.nodes,
            searched_diag.tt_cutoffs,
            searched_diag.null_move_cutoffs,
            searched_diag.futility_prunes,
            searched_diag.hashfull
        );
        println!(
            "root_order={}",
            root_order.iter().map(|mv| mv.to_uci()).collect::<Vec<_>>().join(",")
        );

        for (index, mv) in root_order.iter().enumerate() {
            let mut child_board = board.clone();
            child_board.make_move(mv);

            let mut child_engine = SearchEngine::new(hash_mb);
            child_engine.use_tt = use_tt;
            child_engine.use_null_move = use_null;
            child_engine.use_lmr = use_lmr;
            child_engine.use_futility_pruning = use_futility;
            child_engine.collect_quiescence_diagnostics = true;

            let child_depth = (depth - 1).max(0);
            let (_child_best, child_score) =
                child_engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&child_board, child_depth, None);
            let diagnostics = child_engine.diagnostics();
            let pv = child_engine
                .pv
                .iter()
                .map(|m| m.to_uci())
                .collect::<Vec<_>>()
                .join(" ");
            let root_score = -child_score;

            println!(
                "root_id_verify[{}]={} score_cp={} child_nodes={} child_tt_cutoffs={} child_null_cutoffs={} child_futility_prunes={} child_hashfull={} child_pv={}",
                index,
                mv.to_uci(),
                root_score,
                diagnostics.nodes,
                diagnostics.tt_cutoffs,
                diagnostics.null_move_cutoffs,
                diagnostics.futility_prunes,
                diagnostics.hashfull,
                pv
            );
        }
    } else if let Some(limit) = verify_root {
        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;

        let (best_move, score) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let diagnostics = engine.diagnostics();
        println!("depth={depth}");
        println!("root_verification_count={limit}");
        println!(
            "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
            best_move.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            score,
            diagnostics.nodes,
            diagnostics.tt_cutoffs,
            diagnostics.null_move_cutoffs,
            diagnostics.futility_prunes,
            diagnostics.hashfull
        );

        let (inherit_tt, inherit_history) = match verify_root_state.as_str() {
            "inherited" => (true, true),
            "fresh-tt" => (false, true),
            "fresh-history" => (true, false),
            "fresh-all" => (false, false),
            other => {
                eprintln!("invalid --verify-root-state: {other}");
                process::exit(2);
            }
        };
        println!("root_verification_state={verify_root_state}");

        for verification in engine.diagnostic_verify_root_moves_with_state(
            &board,
            depth,
            limit,
            inherit_tt,
            inherit_history,
        ) {
            let pv = verification
                .pv
                .iter()
                .map(|mv| mv.to_uci())
                .collect::<Vec<_>>()
                .join(" ");
            let tt_flag = verification
                .tt_flag
                .map(|flag| match flag {
                    0 => "EXACT",
                    1 => "ALPHA",
                    2 => "BETA",
                    _ => "UNKNOWN",
                })
                .unwrap_or("NONE");
            let tt_depth = verification
                .tt_depth
                .map(|depth| depth.to_string())
                .unwrap_or_else(|| "-".to_string());
            let tt_score = verification
                .tt_score
                .map(|score| score.to_string())
                .unwrap_or_else(|| "-".to_string());
            println!(
                "root_verify[{}]={} score_cp={} child_tt_depth={} child_tt_score={} child_tt_flag={} nodes={} tt_cutoffs={} null_cutoffs={} futility_prunes={} hashfull={} child_pv={}",
                verification.index,
                verification.mv.to_uci(),
                verification.score,
                tt_depth,
                tt_score,
                tt_flag,
                verification.nodes,
                verification.tt_cutoffs,
                verification.null_move_cutoffs,
                verification.futility_prunes,
                verification.hashfull,
                pv
            );
        }
    } else if root_static_trace {
        if backend == DiagnosticBackend::Uci {
            let result =
                search_with_uci_backend(&board, depth, hash_mb, threads, use_tt, use_null, use_lmr);
            println!("depth={depth}");
            println!("backend=uci");
            println!("threads={threads}");
            println!("root_static_margin={root_static_margin}");
            println!(
                "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
                result
                    .best_move
                    .map(|mv| mv.to_uci())
                    .unwrap_or_else(|| "<none>".to_string()),
                result.score,
                result.nodes,
                result.tt_cutoffs,
                result.null_move_cutoffs,
                result.futility_prunes,
                result.hashfull
            );
            print_root_static_trace(&board, &result.root_trace, trace_depth, root_static_margin);
            return;
        }

        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;

        let (best_move, score) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let diagnostics = engine.diagnostics();
        println!("depth={depth}");
        println!("root_static_margin={root_static_margin}");
        println!(
            "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
            best_move.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            score,
            diagnostics.nodes,
            diagnostics.tt_cutoffs,
            diagnostics.null_move_cutoffs,
            diagnostics.futility_prunes,
            diagnostics.hashfull
        );

        print_root_static_trace(&board, &engine.root_trace, trace_depth, root_static_margin);
    } else if root_trace {
        if backend == DiagnosticBackend::Uci {
            let result =
                search_with_uci_backend(&board, depth, hash_mb, threads, use_tt, use_null, use_lmr);
            println!("depth={depth}");
            println!("backend=uci");
            println!("threads={threads}");
            println!(
                "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
                result
                    .best_move
                    .map(|mv| mv.to_uci())
                    .unwrap_or_else(|| "<none>".to_string()),
                result.score,
                result.nodes,
                result.tt_cutoffs,
                result.null_move_cutoffs,
                result.futility_prunes,
                result.hashfull
            );

            for trace in &result.root_trace {
                if trace_depth.is_some_and(|depth| trace.depth != depth) {
                    continue;
                }

                println!(
                    "root_trace depth={} index={} move={} score_cp={} alpha_before={} beta={}",
                    trace.depth,
                    trace.index,
                    trace.mv.to_uci(),
                    trace.score,
                    trace.alpha_before,
                    trace.beta
                );
            }
            return;
        }

        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;

        let (best_move, score) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let diagnostics = engine.diagnostics();
        println!("depth={depth}");
        println!(
            "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
            best_move.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            score,
            diagnostics.nodes,
            diagnostics.tt_cutoffs,
            diagnostics.null_move_cutoffs,
            diagnostics.futility_prunes,
            diagnostics.hashfull
        );

        for trace in &engine.root_trace {
            if trace_depth.is_some_and(|depth| trace.depth != depth) {
                continue;
            }

            println!(
                "root_trace depth={} index={} move={} score_cp={} alpha_before={} beta={}",
                trace.depth,
                trace.index,
                trace.mv.to_uci(),
                trace.score,
                trace.alpha_before,
                trace.beta
            );
        }
    } else if sweep {
        if backend == DiagnosticBackend::Uci {
            for current_depth in 1..=depth {
                let result = search_with_uci_backend(
                    &board,
                    current_depth,
                    hash_mb,
                    threads,
                    use_tt,
                    use_null,
                    use_lmr,
                );
                let pv = result
                    .pv
                    .iter()
                    .map(|mv| mv.to_uci())
                    .collect::<Vec<_>>()
                    .join(" ");

                println!(
                    "depth={} backend=uci threads={} bestmove={} score_cp={} nodes={} tt_cutoffs={} null_move_cutoffs={} futility_prunes={} lmr_reductions={} lmr_researches={} hashfull={} pv={}",
                    current_depth,
                    threads,
                    result
                        .best_move
                        .map(|mv| mv.to_uci())
                        .unwrap_or_else(|| "<none>".to_string()),
                    result.score,
                    result.nodes,
                    result.tt_cutoffs,
                    result.null_move_cutoffs,
                    result.futility_prunes,
                    result.lmr_reductions,
                    result.lmr_researches,
                    result.hashfull,
                    pv
                );
            }
            return;
        }

        for current_depth in 1..=depth {
            let mut engine = SearchEngine::new(hash_mb);
            engine.use_tt = use_tt;
            engine.use_null_move = use_null;
            engine.use_lmr = use_lmr;
            engine.use_futility_pruning = use_futility;
            engine.collect_quiescence_diagnostics = true;

            let (best_move, score) =
                engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, current_depth, None);
            let diagnostics = engine.diagnostics();
            let pv = engine.pv.iter().map(|mv| mv.to_uci()).collect::<Vec<_>>().join(" ");
            let tt_move = engine
                .diagnostic_root_tt_move(&board)
                .map(|mv| mv.to_uci())
                .unwrap_or_else(|| "<none>".to_string());
            let tt_flag = engine
                .diagnostic_root_tt_data(&board)
                .map(|data| match data.flag {
                    0 => "EXACT",
                    1 => "ALPHA",
                    2 => "BETA",
                    _ => "UNKNOWN",
                })
                .unwrap_or("NONE");
            let root_order = engine
                .diagnostic_root_ordering(&board, 5)
                .into_iter()
                .map(|mv| mv.to_uci())
                .collect::<Vec<_>>()
                .join(",");

            println!(
                "depth={} bestmove={} score_cp={} nodes={} tt_cutoffs={} null_move_cutoffs={} futility_prunes={} lmr_reductions={} lmr_researches={} qnodes={} qcheck_nodes={} qevasion_moves={} qcapture_moves={} hashfull={} tt_move={} tt_flag={} root_order={} pv={}",
                current_depth,
                best_move.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
                score,
                diagnostics.nodes,
                diagnostics.tt_cutoffs,
                diagnostics.null_move_cutoffs,
                diagnostics.futility_prunes,
                diagnostics.lmr_reductions,
                diagnostics.lmr_researches,
                diagnostics.quiescence_nodes,
                diagnostics.quiescence_check_nodes,
                diagnostics.quiescence_evasion_moves,
                diagnostics.quiescence_capture_moves,
                diagnostics.hashfull,
                tt_move,
                tt_flag,
                root_order,
                pv
            );
        }
    } else if let Some(limit) = root_scores {
        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;

        let (searched_best, searched_score) =
            engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let searched_diag = engine.diagnostics();
        let root_order = engine.diagnostic_root_ordering(&board, limit);
        println!("depth={depth}");
        println!("root_score_count={limit}");
        println!(
            "searched_bestmove={} searched_score_cp={} searched_nodes={} searched_tt_cutoffs={} searched_null_cutoffs={} searched_futility_prunes={} searched_hashfull={}",
            searched_best.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()),
            searched_score,
            searched_diag.nodes,
            searched_diag.tt_cutoffs,
            searched_diag.null_move_cutoffs,
            searched_diag.futility_prunes,
            searched_diag.hashfull
        );
        println!(
            "root_order={}",
            root_order.iter().map(|mv| mv.to_uci()).collect::<Vec<_>>().join(",")
        );

        for (index, mv) in root_order.iter().enumerate() {
            let mut child_board = board.clone();
            child_board.make_move(mv);

            let mut child_engine = SearchEngine::new(hash_mb);
            child_engine.use_tt = use_tt;
            child_engine.use_null_move = use_null;
            child_engine.use_lmr = use_lmr;
            child_engine.use_futility_pruning = use_futility;
            child_engine.collect_quiescence_diagnostics = true;

            let child_depth = (depth - 1).max(0);
            let (_child_best, child_score) =
                child_engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&child_board, child_depth, None);
            let diagnostics = child_engine.diagnostics();
            let pv = child_engine.pv.iter().map(|m| m.to_uci()).collect::<Vec<_>>().join(" ");
            let root_score = -child_score;

            println!(
                "root_move[{}]={} score_cp={} child_nodes={} child_tt_cutoffs={} child_null_cutoffs={} child_futility_prunes={} child_hashfull={} child_pv={}",
                index,
                mv.to_uci(),
                root_score,
                diagnostics.nodes,
                diagnostics.tt_cutoffs,
                diagnostics.null_move_cutoffs,
                diagnostics.futility_prunes,
                diagnostics.hashfull,
                pv
            );
        }
    } else {
        if backend == DiagnosticBackend::Uci {
            let result =
                search_with_uci_backend(&board, depth, hash_mb, threads, use_tt, use_null, use_lmr);
            let pv = result
                .pv
                .iter()
                .map(|mv| mv.to_uci())
                .collect::<Vec<_>>()
                .join(" ");

            println!("depth={depth}");
            println!("backend=uci");
            println!("threads={threads}");
            println!(
                "bestmove={}",
                result
                    .best_move
                    .map(|mv| mv.to_uci())
                    .unwrap_or_else(|| "<none>".to_string())
            );
            println!("score_cp={}", result.score);
            println!("nodes={}", result.nodes);
            println!("tt_cutoffs={}", result.tt_cutoffs);
            println!("null_move_cutoffs={}", result.null_move_cutoffs);
            println!("futility_prunes={}", result.futility_prunes);
            println!("lmr_reductions={}", result.lmr_reductions);
            println!("lmr_researches={}", result.lmr_researches);
            println!("hashfull={}", result.hashfull);
            println!("pv={pv}");
            return;
        }

        let mut engine = SearchEngine::new(hash_mb);
        engine.use_tt = use_tt;
        engine.use_null_move = use_null;
        engine.use_lmr = use_lmr;
        engine.use_futility_pruning = use_futility;
        engine.collect_quiescence_diagnostics = true;
        engine.selectivity_trace_limit = selectivity_trace.unwrap_or(0);
        engine.selectivity_trace_kind = selectivity_trace_kind;
        engine.selectivity_trace_min_depth = selectivity_trace_min_depth;
        engine.selectivity_trace_min_ply = selectivity_trace_min_ply;

        let (best_move, score) = engine.search::<fn(i32, i32, u64, u64, &str, usize, u64)>(&board, depth, None);
        let diagnostics = engine.diagnostics();
        let pv = engine.pv.iter().map(|mv| mv.to_uci()).collect::<Vec<_>>().join(" ");

        println!("depth={depth}");
        println!("bestmove={}", best_move.map(|mv| mv.to_uci()).unwrap_or_else(|| "<none>".to_string()));
        println!("score_cp={score}");
        println!("nodes={}", diagnostics.nodes);
        println!("tt_cutoffs={}", diagnostics.tt_cutoffs);
        println!("null_move_cutoffs={}", diagnostics.null_move_cutoffs);
        println!("futility_prunes={}", diagnostics.futility_prunes);
        println!("lmr_reductions={}", diagnostics.lmr_reductions);
        println!("lmr_researches={}", diagnostics.lmr_researches);
        println!("quiescence_nodes={}", diagnostics.quiescence_nodes);
        println!("quiescence_check_nodes={}", diagnostics.quiescence_check_nodes);
        println!("quiescence_evasion_moves={}", diagnostics.quiescence_evasion_moves);
        println!("quiescence_capture_moves={}", diagnostics.quiescence_capture_moves);
        println!("hashfull={}", diagnostics.hashfull);
        println!("pv={pv}");
        for trace in &engine.selectivity_trace {
            let kind = match trace.kind {
                SelectivityTraceKind::FutilityPrune => "futility",
                SelectivityTraceKind::LmrReduction => "lmr",
            };
            let static_eval = trace
                .static_eval
                .map(|score| score.to_string())
                .unwrap_or_else(|| "-".to_string());
            let alpha = trace.alpha.map(|score| score.to_string()).unwrap_or_else(|| "-".to_string());
            let reduction = trace
                .reduction
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string());
            let history_score = trace
                .history_score
                .map(|score| score.to_string())
                .unwrap_or_else(|| "-".to_string());
            println!(
                "selectivity_trace kind={} ply={} depth={} index={} move={} static_eval={} alpha={} reduction={} history_score={} gives_check={}",
                kind,
                trace.ply,
                trace.depth,
                trace.moves_searched,
                trace.mv.to_uci(),
                static_eval,
                alpha,
                reduction,
                history_score,
                trace.gives_check
            );
        }
    }
}
