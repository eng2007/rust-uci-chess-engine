//! OpusChess - UCI Protocol Module
//!
//! This module implements the Universal Chess Interface (UCI) protocol,
//! allowing the engine to communicate with chess GUIs.

use std::io::{self, BufRead, Write};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use crate::evaluation::evaluate_breakdown;
use crate::search_core::{CONTEMPT, MATE_SCORE_THRESHOLD};
use crate::types::*;
use crate::board::{Board, Move};
use crate::move_generator::MoveGenerator;
use crate::parallel_search::{FourWayParallelSearchEngine, ParallelSearchEngine, TwoWayParallelSearchEngine};

// Engine identification
const ENGINE_NAME: &str = "OpusChess";
const ENGINE_AUTHOR: &str = "AI Assistant";
const ENGINE_VERSION: &str = "2.2";

/// UCI option representation
#[derive(Clone)]
pub struct UCIOption {
    pub name: String,
    pub opt_type: String,
    pub default: String,
    pub value: String,
    pub min: Option<i32>,
    pub max: Option<i32>,
}

impl UCIOption {
    pub fn spin(name: &str, default: i32, min: i32, max: i32) -> Self {
        UCIOption {
            name: name.to_string(),
            opt_type: "spin".to_string(),
            default: default.to_string(),
            value: default.to_string(),
            min: Some(min),
            max: Some(max),
        }
    }

    pub fn check(name: &str, default: bool) -> Self {
        UCIOption {
            name: name.to_string(),
            opt_type: "check".to_string(),
            default: if default { "true".to_string() } else { "false".to_string() },
            value: if default { "true".to_string() } else { "false".to_string() },
            min: None,
            max: None,
        }
    }

    pub fn button(name: &str) -> Self {
        UCIOption {
            name: name.to_string(),
            opt_type: "button".to_string(),
            default: String::new(),
            value: String::new(),
            min: None,
            max: None,
        }
    }

    pub fn to_uci_string(&self) -> String {
        let mut s = format!("option name {} type {}", self.name, self.opt_type);

        match self.opt_type.as_str() {
            "spin" => {
                s.push_str(&format!(" default {} min {} max {}",
                    self.default,
                    self.min.unwrap_or(0),
                    self.max.unwrap_or(1000)));
            }
            "check" => {
                s.push_str(&format!(" default {}", self.default));
            }
            _ => {}
        }

        s
    }

    pub fn set_value(&mut self, value_str: &str) -> bool {
        match self.opt_type.as_str() {
            "spin" => {
                if let Ok(val) = value_str.parse::<i32>() {
                    if let (Some(min), Some(max)) = (self.min, self.max) {
                        if val >= min && val <= max {
                            self.value = val.to_string();
                            return true;
                        }
                    }
                }
            }
            "check" => {
                self.value = if value_str.to_lowercase() == "true" {
                    "true".to_string()
                } else {
                    "false".to_string()
                };
                return true;
            }
            _ => {}
        }
        false
    }

    pub fn get_int(&self) -> i32 {
        self.value.parse().unwrap_or(0)
    }

    pub fn get_bool(&self) -> bool {
        self.value.to_lowercase() == "true"
    }
}

/// UCI protocol handler
pub struct UCIProtocol {
    board: Board,
    move_generator: MoveGenerator,
    search_engine: ParallelSearchEngine,
    running: bool,
    debug_mode: bool,
    options: Vec<UCIOption>,
    search_handle: Option<JoinHandle<()>>,
    current_search_stop: Option<Arc<AtomicBool>>,
    current_search_time_control: Option<Arc<Mutex<ActiveTimeControl>>>,
}

#[derive(Clone, Copy, Debug)]
struct SearchTimeLimits {
    soft_ms: Option<u64>,
    hard_ms: Option<u64>,
}

#[derive(Default)]
struct PanicTimeState {
    last_score: Option<i32>,
    last_best_move: Option<String>,
    extensions_used: u8,
}

struct ActiveTimeControl {
    start_time: Instant,
    soft_ms: Option<u64>,
    hard_ms: Option<u64>,
    pending_limits: Option<SearchTimeLimits>,
}

impl ActiveTimeControl {
    fn new_active(limits: SearchTimeLimits) -> Self {
        ActiveTimeControl {
            start_time: Instant::now(),
            soft_ms: limits.soft_ms,
            hard_ms: limits.hard_ms,
            pending_limits: None,
        }
    }

    fn new_ponder(pending_limits: SearchTimeLimits) -> Self {
        ActiveTimeControl {
            start_time: Instant::now(),
            soft_ms: None,
            hard_ms: None,
            pending_limits: Some(pending_limits),
        }
    }

    fn elapsed_ms(&self) -> u64 {
        self.start_time.elapsed().as_millis() as u64
    }

    fn activate_pending(&mut self) -> bool {
        if let Some(limits) = self.pending_limits.take() {
            self.start_time = Instant::now();
            self.soft_ms = limits.soft_ms;
            self.hard_ms = limits.hard_ms;
            true
        } else {
            false
        }
    }
}

fn root_pv_move(pv: &str) -> Option<String> {
    pv.split_whitespace()
        .next()
        .filter(|mv| !mv.is_empty())
        .map(str::to_string)
}

fn maybe_extend_soft_limit(
    base_soft_ms: u64,
    current_soft_ms: u64,
    hard_ms: u64,
    depth: i32,
    score: i32,
    pv: &str,
    state: &mut PanicTimeState,
) -> u64 {
    let current_best_move = root_pv_move(pv);
    let mut severity = 0;

    if depth >= 4 {
        if let Some(previous_score) = state.last_score {
            let score_drop = previous_score - score;
            if score_drop >= 200 {
                severity += 2;
            } else if score_drop >= 80 {
                severity += 1;
            }

            if previous_score.abs() >= MATE_SCORE_THRESHOLD || score.abs() >= MATE_SCORE_THRESHOLD {
                severity += 2;
            }
        }

        if depth >= 6 {
            if let (Some(previous_move), Some(current_move)) = (&state.last_best_move, &current_best_move) {
                if previous_move != current_move {
                    severity += 1;
                }
            }
        }
    }

    let mut new_soft_ms = current_soft_ms;
    if severity > 0 && state.extensions_used < 2 && current_soft_ms < hard_ms {
        let extension = match severity {
            1 => (base_soft_ms / 6).max(10),
            2 => (base_soft_ms / 3).max(20),
            _ => (base_soft_ms / 2).max(30),
        };

        new_soft_ms = current_soft_ms.saturating_add(extension).min(hard_ms);
        if new_soft_ms > current_soft_ms {
            state.extensions_used += 1;
        }
    }

    state.last_score = Some(score);
    state.last_best_move = current_best_move;

    new_soft_ms
}

fn effective_search_threads(configured_threads: usize, limits: SearchTimeLimits, ponder: bool) -> usize {
    let configured_threads = configured_threads.max(1);
    if ponder || configured_threads == 1 {
        return configured_threads;
    }

    let hard_budget = limits.hard_ms.or(limits.soft_ms).unwrap_or(u64::MAX);
    if hard_budget <= 64 {
        1
    } else {
        configured_threads
    }
}

impl UCIProtocol {
    pub fn new() -> Self {
        let num_threads = num_cpus::get();
        let mut protocol = UCIProtocol {
            board: Board::new(),
            move_generator: MoveGenerator::new(),
            search_engine: ParallelSearchEngine::new(64, num_threads),
            running: true,
            debug_mode: false,
            options: Vec::new(),
            search_handle: None,
            current_search_stop: None,
            current_search_time_control: None,
        };

        protocol.init_options();
        protocol
    }

    fn init_options(&mut self) {
        let default_threads = num_cpus::get() as i32;
        self.options = vec![
            UCIOption::spin("Threads", default_threads, 1, 256),
            UCIOption::spin("Hash", 64, 1, 1024),
            UCIOption::spin("Depth", 10, 1, 30),
            UCIOption::check("Ponder", true),
            UCIOption::check("UseTranspositionTable", true),
            UCIOption::check("UseNullMove", true),
            UCIOption::check("UseLMR", true),
            UCIOption::spin("Contempt", CONTEMPT, 0, 200),
            UCIOption::check("RootIdRerank", false),
            UCIOption::spin("RootIdRerankMoves", 4, 1, 16),
            UCIOption::spin("RootIdRerankMargin", 20, 0, 500),
            UCIOption::spin("RootIdRerankMinDepth", 6, 1, 30),
            UCIOption::button("Clear Hash"),
        ];
    }

    fn apply_options(&mut self) {
        for opt in &self.options {
            match opt.name.as_str() {
                "Threads" => {
                    let threads = opt.get_int() as usize;
                    self.search_engine.set_threads(threads);
                }
                "Hash" => {
                    let size = opt.get_int() as usize;
                    let threads = self.search_engine.num_threads;
                    let use_tt = self.search_engine.use_tt;
                    let use_null_move = self.search_engine.use_null_move;
                    let use_lmr = self.search_engine.use_lmr;
                    let contempt = self.search_engine.contempt;
                    let root_id_rerank = self.search_engine.root_id_rerank;
                    let root_id_rerank_moves = self.search_engine.root_id_rerank_moves;
                    let root_id_rerank_margin = self.search_engine.root_id_rerank_margin;
                    let root_id_rerank_min_depth = self.search_engine.root_id_rerank_min_depth;

                    self.search_engine = ParallelSearchEngine::new(size, threads);
                    self.search_engine.use_tt = use_tt;
                    self.search_engine.use_null_move = use_null_move;
                    self.search_engine.use_lmr = use_lmr;
                    self.search_engine.contempt = contempt;
                    self.search_engine.root_id_rerank = root_id_rerank;
                    self.search_engine.root_id_rerank_moves = root_id_rerank_moves;
                    self.search_engine.root_id_rerank_margin = root_id_rerank_margin;
                    self.search_engine.root_id_rerank_min_depth = root_id_rerank_min_depth;
                }
                "UseTranspositionTable" => {
                    self.search_engine.use_tt = opt.get_bool();
                }
                "UseNullMove" => {
                    self.search_engine.use_null_move = opt.get_bool();
                }
                "UseLMR" => {
                    self.search_engine.use_lmr = opt.get_bool();
                }
                "Contempt" => {
                    self.search_engine.contempt = opt.get_int().clamp(0, 200);
                }
                "RootIdRerank" => {
                    self.search_engine.root_id_rerank = opt.get_bool();
                }
                "RootIdRerankMoves" => {
                    self.search_engine.root_id_rerank_moves = opt.get_int().max(1) as usize;
                }
                "RootIdRerankMargin" => {
                    self.search_engine.root_id_rerank_margin = opt.get_int();
                }
                "RootIdRerankMinDepth" => {
                    self.search_engine.root_id_rerank_min_depth = opt.get_int();
                }
                _ => {}
            }
        }
    }

    pub fn run(&mut self) {
        let stdin = io::stdin();

        for line in stdin.lock().lines() {
            if let Ok(line) = line {
                let line = line.trim();
                if !line.is_empty() {
                    self.process_command(line);
                }
                if !self.running {
                    break;
                }
            }
        }
    }

    fn process_command(&mut self, line: &str) {
        self.reap_finished_search();

        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            return;
        }

        let command = parts[0];
        let args: Vec<&str> = parts[1..].to_vec();

        match command {
            "uci" => self.cmd_uci(),
            "isready" => self.cmd_isready(),
            "setoption" => self.cmd_setoption(&args),
            "ucinewgame" => self.cmd_ucinewgame(),
            "position" => self.cmd_position(&args),
            "go" => self.cmd_go(&args),
            "ponderhit" => self.cmd_ponderhit(),
            "stop" => self.cmd_stop(),
            "quit" => self.cmd_quit(),
            "debug" => self.cmd_debug(&args),
            "d" => self.cmd_display(),
            "eval" => self.cmd_eval(),
            "perft" => self.cmd_perft(&args),
            "bench" => self.cmd_bench(&args),
            _ => {
                if self.debug_mode {
                    self.send(&format!("info string Unknown command: {}", command));
                }
            }
        }
    }

    fn send(&self, message: &str) {
        println!("{}", message);
        io::stdout().flush().ok();
    }

    fn cmd_uci(&self) {
        self.send(&format!("id name {} {}", ENGINE_NAME, ENGINE_VERSION));
        self.send(&format!("id author {}", ENGINE_AUTHOR));

        for option in &self.options {
            self.send(&option.to_uci_string());
        }

        self.send("uciok");
    }

    fn cmd_setoption(&mut self, args: &[&str]) {
        self.stop_search_and_wait();

        if args.len() < 2 || args[0] != "name" {
            return;
        }

        // Parse option name and value
        let mut name_parts = Vec::new();
        let mut value_str = None;
        let mut i = 1;

        while i < args.len() {
            if args[i] == "value" {
                i += 1;
                if i < args.len() {
                    value_str = Some(args[i..].join(" "));
                }
                break;
            }
            name_parts.push(args[i]);
            i += 1;
        }

        let name = name_parts.join(" ");

        // Find and set the option
        let mut opt_set_msg: Option<String> = None;
        let mut clear_hash = false;
        for opt in &mut self.options {
            if opt.name == name {
                if opt.opt_type == "button" {
                    if name == "Clear Hash" {
                        clear_hash = true;
                    }
                } else if let Some(ref val) = value_str {
                    if opt.set_value(val) {
                        if self.debug_mode {
                            opt_set_msg = Some(format!("info string Option {} set to {}", name, opt.value));
                        }
                    }
                }
                break;
            }
        }
        if let Some(msg) = opt_set_msg {
            self.send(&msg);
        }
        if clear_hash {
            self.search_engine.clear_tt();
            if self.debug_mode {
                self.send("info string Hash table cleared");
            }
        }

        self.apply_options();
    }

    fn cmd_isready(&self) {
        self.send("readyok");
    }

    fn cmd_ucinewgame(&mut self) {
        self.stop_search_and_wait();
        self.board = Board::new();
        self.search_engine.clear_tt();
    }

    fn cmd_position(&mut self, args: &[&str]) {
        if args.is_empty() {
            return;
        }

        let mut moves_index: Option<usize> = None;

        if args[0] == "startpos" {
            self.board = Board::new();
            if args.len() > 1 && args[1] == "moves" {
                moves_index = Some(2);
            }
        } else if args[0] == "fen" {
            let mut fen_parts = Vec::new();
            let mut i = 1;
            while i < args.len() && args[i] != "moves" {
                fen_parts.push(args[i]);
                i += 1;
            }

            if !fen_parts.is_empty() {
                let fen = fen_parts.join(" ");
                if let Some(board) = Board::from_fen(&fen) {
                    self.board = board;
                }
            }

            if i < args.len() && args[i] == "moves" {
                moves_index = Some(i + 1);
            }
        }

        if let Some(idx) = moves_index {
            for move_str in &args[idx..] {
                if let Some(mv) = self.parse_move(move_str) {
                    self.board.make_move(&mv);
                }
            }
        }
    }

    fn parse_move(&self, move_str: &str) -> Option<Move> {
        if move_str.len() < 4 {
            return None;
        }

        let from_sq = parse_square(&move_str[0..2])?;
        let to_sq = parse_square(&move_str[2..4])?;

        let promotion = if move_str.len() == 5 {
            match move_str.chars().nth(4)? {
                'q' | 'Q' => QUEEN,
                'r' | 'R' => ROOK,
                'b' | 'B' => BISHOP,
                'n' | 'N' => KNIGHT,
                _ => 0,
            }
        } else {
            0
        };

        let legal_moves = self.move_generator.generate_legal_moves(&self.board);

        // Find matching legal move
        for mv in &legal_moves {
            if mv.from_sq == from_sq && mv.to_sq == to_sq {
                if promotion != 0 {
                    if mv.promotion == promotion {
                        return Some(*mv);
                    }
                } else if mv.promotion == 0 {
                    return Some(*mv);
                }
            }
        }

        // Fallback: return any matching move
        for mv in &legal_moves {
            if mv.from_sq == from_sq && mv.to_sq == to_sq {
                return Some(*mv);
            }
        }

        None
    }

    fn cmd_go(&mut self, args: &[&str]) {
        self.stop_search_and_wait();

        let mut depth = 6;
        let mut infinite = false;
        let mut ponder = false;
        let mut movetime_ms: Option<u64> = None;
        let mut wtime_ms: Option<u64> = None;
        let mut btime_ms: Option<u64> = None;
        let mut winc_ms: u64 = 0;
        let mut binc_ms: u64 = 0;
        let mut moves_to_go: Option<u64> = None;

        // Parse depth option
        for opt in &self.options {
            if opt.name == "Depth" {
                depth = opt.get_int();
            }
        }

        let mut i = 0;
        while i < args.len() {
            match args[i] {
                "depth" if i + 1 < args.len() => {
                    if let Ok(d) = args[i + 1].parse::<i32>() {
                        depth = d;
                    }
                    i += 2;
                }
                "infinite" => {
                    infinite = true;
                    depth = 30;
                    i += 1;
                }
                "ponder" => {
                    ponder = true;
                    depth = 30;
                    i += 1;
                }
                "wtime" if i + 1 < args.len() => {
                    wtime_ms = args[i + 1].parse::<u64>().ok();
                    i += 2;
                }
                "btime" if i + 1 < args.len() => {
                    btime_ms = args[i + 1].parse::<u64>().ok();
                    i += 2;
                }
                "winc" if i + 1 < args.len() => {
                    winc_ms = args[i + 1].parse::<u64>().unwrap_or(0);
                    i += 2;
                }
                "binc" if i + 1 < args.len() => {
                    binc_ms = args[i + 1].parse::<u64>().unwrap_or(0);
                    i += 2;
                }
                "movestogo" if i + 1 < args.len() => {
                    moves_to_go = args[i + 1].parse::<u64>().ok();
                    i += 2;
                }
                "movetime" if i + 1 < args.len() => {
                    movetime_ms = args[i + 1].parse::<u64>().ok();
                    i += 2;
                }
                _ => {
                    i += 1;
                }
            }
        }

        depth = depth.min(30);
        let time_limits = self.compute_time_limits(
            infinite,
            movetime_ms,
            wtime_ms,
            btime_ms,
            winc_ms,
            binc_ms,
            moves_to_go,
        );

        let mut engine = self.search_engine.fork_for_search();
        engine.set_threads(effective_search_threads(self.search_engine.num_threads, time_limits, ponder));
        let stop_handle = engine.stop_handle();
        let board = self.board.clone();
        let move_generator = MoveGenerator::new();
        let time_control = Arc::new(Mutex::new(if ponder {
            ActiveTimeControl::new_ponder(time_limits)
        } else {
            ActiveTimeControl::new_active(time_limits)
        }));

        self.current_search_stop = Some(Arc::clone(&stop_handle));
        self.current_search_time_control = Some(Arc::clone(&time_control));
        self.search_handle = Some(thread::spawn(move || {
            if ponder || time_limits.hard_ms.is_some() {
                let stop = Arc::clone(&stop_handle);
                let hard_control = Arc::clone(&time_control);
                thread::spawn(move || {
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }

                        let should_stop = {
                            let control = hard_control.lock().unwrap();
                            control.hard_ms.map(|hard_ms| control.elapsed_ms() >= hard_ms).unwrap_or(false)
                        };

                        if should_stop {
                            stop.store(true, Ordering::SeqCst);
                            break;
                        }

                        thread::sleep(Duration::from_millis(5));
                    }
                });
            }

            let base_soft_limit_ms = time_limits.soft_ms;
            let mut panic_state = PanicTimeState::default();
            let soft_stop = Arc::clone(&stop_handle);
            let soft_control = Arc::clone(&time_control);
            let (best_move, _score) = engine.search(&board, depth, Some(move |d: i32, s: i32, n: u64, t: u64, pv: &str, hf: usize, nps: u64| {
                let score_str = if s.abs() > 40000 {
                    let mate_distance = (50000 - s.abs() + 1) / 2;
                    if s > 0 {
                        format!("mate {}", mate_distance)
                    } else {
                        format!("mate -{}", mate_distance)
                    }
                } else {
                    format!("cp {}", s)
                };

                println!(
                    "info depth {} score {} nodes {} time {} nps {} hashfull {} pv {}",
                    d, score_str, n, t, nps, hf, pv
                );
                io::stdout().flush().ok();

                let should_stop = {
                    let mut control = soft_control.lock().unwrap();

                    if let (Some(base_soft_ms), Some(soft_ms), Some(hard_ms)) =
                        (base_soft_limit_ms, control.soft_ms, control.hard_ms)
                    {
                        control.soft_ms = Some(maybe_extend_soft_limit(
                            base_soft_ms,
                            soft_ms,
                            hard_ms,
                            d,
                            s,
                            pv,
                            &mut panic_state,
                        ));
                    }

                    control.soft_ms.map(|soft_ms| control.elapsed_ms() >= soft_ms).unwrap_or(false)
                };

                if should_stop {
                    soft_stop.store(true, Ordering::SeqCst);
                }
            }));

            let mut ponder_str = String::new();
            if engine.pv.len() >= 2 {
                ponder_str = format!(" ponder {}", engine.pv[1].to_uci());
            }

            if let Some(mv) = best_move {
                println!("bestmove {}{}", mv.to_uci(), ponder_str);
            } else {
                let legal_moves = move_generator.generate_legal_moves(&board);
                if let Some(mv) = legal_moves.first() {
                    println!("bestmove {}", mv.to_uci());
                } else {
                    println!("bestmove 0000");
                }
            }
            io::stdout().flush().ok();
        }));
    }

    fn cmd_ponderhit(&mut self) {
        if let Some(time_control) = &self.current_search_time_control {
            let mut control = time_control.lock().unwrap();
            control.activate_pending();
        }
    }

    fn cmd_stop(&mut self) {
        if let Some(stop) = &self.current_search_stop {
            stop.store(true, Ordering::SeqCst);
        }
        self.reap_finished_search();
    }

    fn cmd_quit(&mut self) {
        self.stop_search_and_wait();
        self.running = false;
    }

    fn cmd_debug(&mut self, args: &[&str]) {
        if !args.is_empty() {
            self.debug_mode = args[0] == "on";
        }
    }

    fn cmd_display(&self) {
        self.send(&self.board.display());
        self.send(&format!("FEN: {}", self.board.to_fen()));

        let in_check = self.move_generator.is_in_check(&self.board);
        self.send(&format!("In check: {}", in_check));

        let legal_moves = self.move_generator.generate_legal_moves(&self.board);
        self.send(&format!("Legal moves: {}", legal_moves.len()));

        let move_list: Vec<String> = legal_moves.iter().take(20).map(|m| m.to_uci()).collect();
        let mut moves_str = move_list.join(" ");
        if legal_moves.len() > 20 {
            moves_str.push_str(" ...");
        }
        self.send(&format!("Moves: {}", moves_str));
    }

    fn cmd_eval(&self) {
        let breakdown = evaluate_breakdown(&self.board);

        self.send(&format!(
            "Eval phase={} mg={} eg={} blended={} stm={}",
            breakdown.phase,
            breakdown.middlegame_total(),
            breakdown.endgame_total(),
            breakdown.blended_score(),
            breakdown.side_to_move_score(&self.board),
        ));
        self.send(&format!(
            "Eval material_pst mg={} eg={}",
            breakdown.material_pst.middlegame,
            breakdown.material_pst.endgame
        ));
        self.send(&format!(
            "Eval pawns mg={} eg={}",
            breakdown.pawns.middlegame,
            breakdown.pawns.endgame
        ));
        self.send(&format!(
            "Eval pieces mg={} eg={}",
            breakdown.pieces.middlegame,
            breakdown.pieces.endgame
        ));
        self.send(&format!(
            "Eval mobility mg={} eg={}",
            breakdown.mobility.middlegame,
            breakdown.mobility.endgame
        ));
        self.send(&format!(
            "Eval center mg={} eg={}",
            breakdown.center.middlegame,
            breakdown.center.endgame
        ));
        self.send(&format!(
            "Eval king_safety mg={} eg={}",
            breakdown.king_safety.middlegame,
            breakdown.king_safety.endgame
        ));
        self.send(&format!(
            "Eval positional mg={} eg={}",
            breakdown.positional.middlegame,
            breakdown.positional.endgame
        ));
    }

    fn cmd_perft(&self, args: &[&str]) {
        let depth = args.first()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1);

        let mut board = self.board.clone();
        let nodes = self.perft(&mut board, depth);
        self.send(&format!("Nodes: {}", nodes));
    }

    fn perft(&self, board: &mut Board, depth: usize) -> u64 {
        if depth == 0 {
            return 1;
        }

        let moves = self.move_generator.generate_legal_moves(board);

        if depth == 1 {
            return moves.len() as u64;
        }

        let mut nodes = 0u64;
        for mv in moves {
            let undo = board.make_move(&mv);
            nodes += self.perft(board, depth - 1);
            board.unmake_move(&mv, &undo);
        }

        nodes
    }

    fn cmd_bench(&mut self, args: &[&str]) {
        let positions = [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        ];

        if args.first() == Some(&"scaling") {
            self.cmd_bench_scaling(&positions);
            return;
        }
        if args.first() == Some(&"buckets") {
            self.cmd_bench_buckets(&positions);
            return;
        }

        let configured_threads = self.search_engine.num_threads;
        let single_thread = self.run_bench_suite(&positions, 1);
        let current_threads = if configured_threads > 1 {
            Some(self.run_bench_suite(&positions, configured_threads))
        } else {
            None
        };

        self.send(&format!(
            "info string Benchmark 1 thread: {} nodes in {:.2}s ({} nps, tt_cutoffs {}, null_cutoffs {}, futility_prunes {}, lmr_reductions {}, lmr_researches {})",
            single_thread.nodes,
            single_thread.elapsed_secs,
            single_thread.nps,
            single_thread.tt_cutoffs,
            single_thread.null_move_cutoffs,
            single_thread.futility_prunes,
            single_thread.lmr_reductions,
            single_thread.lmr_researches
        ));

        if let Some(result) = current_threads {
            let nps_gain = if single_thread.nps > 0 {
                result.nps as f64 / single_thread.nps as f64
            } else {
                1.0
            };

            self.send(&format!(
                "info string Benchmark {} threads: {} nodes in {:.2}s ({} nps, x{:.2} nps gain, tt_cutoffs {}, null_cutoffs {}, futility_prunes {}, lmr_reductions {}, lmr_researches {})",
                configured_threads,
                result.nodes,
                result.elapsed_secs,
                result.nps,
                nps_gain,
                result.tt_cutoffs,
                result.null_move_cutoffs,
                result.futility_prunes,
                result.lmr_reductions,
                result.lmr_researches
            ));
        }
    }

    fn cmd_bench_scaling(&self, positions: &[&str]) {
        let mut thread_counts = vec![1usize, 2, 4, 8, 16];
        thread_counts.retain(|&threads| threads <= self.search_engine.num_threads);
        thread_counts.dedup();

        let mut baseline_nps = 0u64;
        for threads in thread_counts {
            let result = self.run_bench_suite(positions, threads);
            if threads == 1 {
                baseline_nps = result.nps;
                self.send(&format!(
                    "info string Scaling {} thread: {} nodes in {:.2}s ({} nps, tt_cutoffs {}, null_cutoffs {}, futility_prunes {}, lmr_reductions {}, lmr_researches {})",
                    threads,
                    result.nodes,
                    result.elapsed_secs,
                    result.nps,
                    result.tt_cutoffs,
                    result.null_move_cutoffs,
                    result.futility_prunes,
                    result.lmr_reductions,
                    result.lmr_researches
                ));
            } else {
                let nps_gain = if baseline_nps > 0 {
                    result.nps as f64 / baseline_nps as f64
                } else {
                    1.0
                };

                self.send(&format!(
                    "info string Scaling {} threads: {} nodes in {:.2}s ({} nps, x{:.2} nps gain, tt_cutoffs {}, null_cutoffs {}, futility_prunes {}, lmr_reductions {}, lmr_researches {})",
                    threads,
                    result.nodes,
                    result.elapsed_secs,
                    result.nps,
                    nps_gain,
                    result.tt_cutoffs,
                    result.null_move_cutoffs,
                    result.futility_prunes,
                    result.lmr_reductions,
                    result.lmr_researches
                ));
            }
        }
    }

    fn cmd_bench_buckets(&self, positions: &[&str]) {
        let two_way = self.run_bench_suite_with_engine::<TwoWayParallelSearchEngine>(positions, self.search_engine.num_threads);
        let four_way = self.run_bench_suite_with_engine::<FourWayParallelSearchEngine>(positions, self.search_engine.num_threads);

        self.send(&format!(
            "info string TT buckets=2: {} nodes in {:.2}s ({} nps, tt_cutoffs {}, null_cutoffs {}, futility_prunes {}, lmr_reductions {}, lmr_researches {})",
            two_way.nodes,
            two_way.elapsed_secs,
            two_way.nps,
            two_way.tt_cutoffs,
            two_way.null_move_cutoffs,
            two_way.futility_prunes,
            two_way.lmr_reductions,
            two_way.lmr_researches
        ));
        self.send(&format!(
            "info string TT buckets=4: {} nodes in {:.2}s ({} nps, tt_cutoffs {}, null_cutoffs {}, futility_prunes {}, lmr_reductions {}, lmr_researches {})",
            four_way.nodes,
            four_way.elapsed_secs,
            four_way.nps,
            four_way.tt_cutoffs,
            four_way.null_move_cutoffs,
            four_way.futility_prunes,
            four_way.lmr_reductions,
            four_way.lmr_researches
        ));

        let gain = if two_way.nps > 0 {
            four_way.nps as f64 / two_way.nps as f64
        } else {
            1.0
        };
        let recommended = if four_way.nps >= two_way.nps { 4 } else { 2 };
        self.send(&format!(
            "info string TT bucket comparison: x{:.2} nps for 4-way vs 2-way, recommend {}-way",
            gain, recommended
        ));
    }

    fn run_bench_suite(&self, positions: &[&str], threads: usize) -> BenchResult {
        self.run_bench_suite_with_engine::<ParallelSearchEngine>(positions, threads)
    }

    fn run_bench_suite_with_engine<E>(&self, positions: &[&str], threads: usize) -> BenchResult
    where
        E: BenchEngine,
    {
        let mut engine = E::new_engine(64, threads);
        *engine.use_tt_mut() = self.search_engine.use_tt;
        *engine.use_null_move_mut() = self.search_engine.use_null_move;
        *engine.use_lmr_mut() = self.search_engine.use_lmr;
        *engine.contempt_mut() = self.search_engine.contempt;

        let mut total_nodes = 0u64;
        let mut total_tt_cutoffs = 0u64;
        let mut total_null_move_cutoffs = 0u64;
        let mut total_futility_prunes = 0u64;
        let mut total_lmr_reductions = 0u64;
        let mut total_lmr_researches = 0u64;
        let start_time = Instant::now();

        for fen in positions {
            if let Some(board) = Board::from_fen(fen) {
                engine.clear_tt();
                engine.search(&board, 5);
                total_nodes += engine.nodes_searched();
                total_tt_cutoffs += engine.tt_cutoffs();
                total_null_move_cutoffs += engine.null_move_cutoffs();
                total_futility_prunes += engine.futility_prunes();
                total_lmr_reductions += engine.lmr_reductions();
                total_lmr_researches += engine.lmr_researches();
            }
        }

        let elapsed = start_time.elapsed();
        let elapsed_secs = elapsed.as_secs_f64();
        let nps = if elapsed_secs > 0.0 {
            (total_nodes as f64 / elapsed_secs) as u64
        } else {
            0
        };

        BenchResult {
            nodes: total_nodes,
            elapsed_secs,
            nps,
            tt_cutoffs: total_tt_cutoffs,
            null_move_cutoffs: total_null_move_cutoffs,
            futility_prunes: total_futility_prunes,
            lmr_reductions: total_lmr_reductions,
            lmr_researches: total_lmr_researches,
        }
    }

    fn compute_time_limits(
        &self,
        infinite: bool,
        movetime_ms: Option<u64>,
        wtime_ms: Option<u64>,
        btime_ms: Option<u64>,
        winc_ms: u64,
        binc_ms: u64,
        moves_to_go: Option<u64>,
    ) -> SearchTimeLimits {
        if infinite {
            return SearchTimeLimits { soft_ms: None, hard_ms: None };
        }

        if let Some(movetime) = movetime_ms {
            let hard_ms = movetime.max(1);
            let margin = (hard_ms / 10).max(5);
            let soft_ms = hard_ms.saturating_sub(margin).max(1);
            return SearchTimeLimits {
                soft_ms: Some(soft_ms),
                hard_ms: Some(hard_ms),
            };
        }

        let (time_left, increment) = if self.board.white_to_move {
            (wtime_ms, winc_ms)
        } else {
            (btime_ms, binc_ms)
        };

        let Some(remaining) = time_left else {
            return SearchTimeLimits { soft_ms: None, hard_ms: None };
        };

        let increment_heavy = increment > 0 && increment.saturating_mul(4) >= remaining;
        let moves_divisor = moves_to_go.unwrap_or(if increment_heavy {
            16
        } else if remaining > 60_000 {
            35
        } else {
            24
        }).max(1);
        let base_budget = remaining / moves_divisor;
        let increment_share = if increment_heavy {
            increment.saturating_mul(3) / 4
        } else {
            increment / 2
        };

        let hard_cap = if moves_to_go.is_some() {
            remaining.saturating_sub(10).max(1)
        } else {
            (remaining / 5).max(1).min(remaining.saturating_sub(10).max(1))
        };

        let soft_ms = (base_budget + increment_share).max(25).min(hard_cap);
        let hard_ms = (soft_ms + soft_ms / 4 + 10).min(hard_cap).max(soft_ms);

        SearchTimeLimits {
            soft_ms: Some(soft_ms),
            hard_ms: Some(hard_ms),
        }
    }
}

struct BenchResult {
    nodes: u64,
    elapsed_secs: f64,
    nps: u64,
    tt_cutoffs: u64,
    null_move_cutoffs: u64,
    futility_prunes: u64,
    lmr_reductions: u64,
    lmr_researches: u64,
}

trait BenchEngine {
    fn new_engine(tt_size_mb: usize, threads: usize) -> Self;
    fn clear_tt(&self);
    fn search(&mut self, board: &Board, depth: i32);
    fn nodes_searched(&self) -> u64;
    fn tt_cutoffs(&self) -> u64;
    fn null_move_cutoffs(&self) -> u64;
    fn futility_prunes(&self) -> u64;
    fn lmr_reductions(&self) -> u64;
    fn lmr_researches(&self) -> u64;
    fn use_tt_mut(&mut self) -> &mut bool;
    fn use_null_move_mut(&mut self) -> &mut bool;
    fn use_lmr_mut(&mut self) -> &mut bool;
    fn contempt_mut(&mut self) -> &mut i32;
}

impl BenchEngine for TwoWayParallelSearchEngine {
    fn new_engine(tt_size_mb: usize, threads: usize) -> Self {
        TwoWayParallelSearchEngine::new(tt_size_mb, threads)
    }

    fn clear_tt(&self) {
        TwoWayParallelSearchEngine::clear_tt(self);
    }

    fn search(&mut self, board: &Board, depth: i32) {
        let _ = TwoWayParallelSearchEngine::search::<fn(i32, i32, u64, u64, &str, usize, u64)>(self, board, depth, None);
    }

    fn nodes_searched(&self) -> u64 {
        self.nodes_searched
    }

    fn tt_cutoffs(&self) -> u64 {
        self.tt_cutoffs
    }

    fn null_move_cutoffs(&self) -> u64 {
        self.null_move_cutoffs
    }

    fn futility_prunes(&self) -> u64 {
        self.futility_prunes
    }

    fn lmr_reductions(&self) -> u64 {
        self.lmr_reductions
    }

    fn lmr_researches(&self) -> u64 {
        self.lmr_researches
    }

    fn use_tt_mut(&mut self) -> &mut bool {
        &mut self.use_tt
    }

    fn use_null_move_mut(&mut self) -> &mut bool {
        &mut self.use_null_move
    }

    fn use_lmr_mut(&mut self) -> &mut bool {
        &mut self.use_lmr
    }

    fn contempt_mut(&mut self) -> &mut i32 {
        &mut self.contempt
    }
}

impl BenchEngine for FourWayParallelSearchEngine {
    fn new_engine(tt_size_mb: usize, threads: usize) -> Self {
        FourWayParallelSearchEngine::new(tt_size_mb, threads)
    }

    fn clear_tt(&self) {
        FourWayParallelSearchEngine::clear_tt(self);
    }

    fn search(&mut self, board: &Board, depth: i32) {
        let _ = FourWayParallelSearchEngine::search::<fn(i32, i32, u64, u64, &str, usize, u64)>(self, board, depth, None);
    }

    fn nodes_searched(&self) -> u64 {
        self.nodes_searched
    }

    fn tt_cutoffs(&self) -> u64 {
        self.tt_cutoffs
    }

    fn null_move_cutoffs(&self) -> u64 {
        self.null_move_cutoffs
    }

    fn futility_prunes(&self) -> u64 {
        self.futility_prunes
    }

    fn lmr_reductions(&self) -> u64 {
        self.lmr_reductions
    }

    fn lmr_researches(&self) -> u64 {
        self.lmr_researches
    }

    fn use_tt_mut(&mut self) -> &mut bool {
        &mut self.use_tt
    }

    fn use_null_move_mut(&mut self) -> &mut bool {
        &mut self.use_null_move
    }

    fn use_lmr_mut(&mut self) -> &mut bool {
        &mut self.use_lmr
    }

    fn contempt_mut(&mut self) -> &mut i32 {
        &mut self.contempt
    }
}

impl Default for UCIProtocol {
    fn default() -> Self {
        UCIProtocol::new()
    }
}

impl UCIProtocol {
    fn reap_finished_search(&mut self) {
        let finished = self.search_handle
            .as_ref()
            .map(|handle| handle.is_finished())
            .unwrap_or(false);

        if finished {
            if let Some(handle) = self.search_handle.take() {
                let _ = handle.join();
            }
            self.current_search_stop = None;
            self.current_search_time_control = None;
        }
    }

    fn stop_search_and_wait(&mut self) {
        if let Some(stop) = &self.current_search_stop {
            stop.store(true, Ordering::SeqCst);
        }

        if let Some(handle) = self.search_handle.take() {
            let _ = handle.join();
        }
        self.current_search_stop = None;
        self.current_search_time_control = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movetime_limits_have_soft_and_hard_bounds() {
        let protocol = UCIProtocol::new();
        let limits = protocol.compute_time_limits(false, Some(200), None, None, 0, 0, None);

        assert_eq!(limits.hard_ms, Some(200));
        assert!(limits.soft_ms.unwrap() < limits.hard_ms.unwrap());
        assert!(limits.soft_ms.unwrap() >= 180);
    }

    #[test]
    fn game_clock_limits_are_capped_in_sudden_death() {
        let protocol = UCIProtocol::new();
        let limits = protocol.compute_time_limits(false, None, Some(5_000), Some(5_000), 0, 0, None);

        assert!(limits.soft_ms.is_some());
        assert!(limits.hard_ms.is_some());
        assert!(limits.soft_ms.unwrap() <= 1_000);
        assert!(limits.hard_ms.unwrap() <= 1_000);
        assert!(limits.hard_ms.unwrap() >= limits.soft_ms.unwrap());
    }

    #[test]
    fn panic_time_extends_soft_limit_after_large_score_drop() {
        let mut state = PanicTimeState::default();

        let first = maybe_extend_soft_limit(300, 300, 450, 4, 60, "e2e4", &mut state);
        let second = maybe_extend_soft_limit(300, first, 450, 5, -80, "e2e4", &mut state);

        assert_eq!(first, 300);
        assert!(second > first);
        assert!(second <= 450);
    }

    #[test]
    fn panic_time_extends_when_root_move_changes_deep_in_search() {
        let mut state = PanicTimeState::default();

        let first = maybe_extend_soft_limit(240, 240, 360, 6, 20, "e2e4", &mut state);
        let second = maybe_extend_soft_limit(240, first, 360, 7, 10, "d2d4", &mut state);

        assert_eq!(first, 240);
        assert!(second > first);
    }

    #[test]
    fn panic_time_never_exceeds_hard_limit() {
        let mut state = PanicTimeState::default();

        let mut soft = 180;
        soft = maybe_extend_soft_limit(180, soft, 200, 6, 30, "e2e4", &mut state);
        soft = maybe_extend_soft_limit(180, soft, 200, 7, -250, "d2d4", &mut state);
        soft = maybe_extend_soft_limit(180, soft, 200, 8, -500, "g1f3", &mut state);

        assert_eq!(soft, 200);
    }

    #[test]
    fn increment_heavy_control_allocates_more_time() {
        let protocol = UCIProtocol::new();
        let flat = protocol.compute_time_limits(false, None, Some(2_000), Some(2_000), 0, 0, None);
        let increment_heavy = protocol.compute_time_limits(false, None, Some(2_000), Some(2_000), 800, 800, None);

        assert!(increment_heavy.soft_ms.unwrap() > flat.soft_ms.unwrap());
        assert!(increment_heavy.hard_ms.unwrap() >= increment_heavy.soft_ms.unwrap());
    }

    #[test]
    fn ponderhit_activates_pending_limits() {
        let pending = SearchTimeLimits {
            soft_ms: Some(150),
            hard_ms: Some(200),
        };
        let mut control = ActiveTimeControl::new_ponder(pending);

        assert!(control.soft_ms.is_none());
        assert!(control.hard_ms.is_none());
        assert!(control.pending_limits.is_some());

        assert!(control.activate_pending());
        assert_eq!(control.soft_ms, Some(150));
        assert_eq!(control.hard_ms, Some(200));
        assert!(control.pending_limits.is_none());
    }

    #[test]
    fn short_budgets_use_single_thread_search() {
        let short = SearchTimeLimits {
            soft_ms: Some(36),
            hard_ms: Some(40),
        };
        let long = SearchTimeLimits {
            soft_ms: Some(180),
            hard_ms: Some(200),
        };

        assert_eq!(effective_search_threads(16, short, false), 1);
        assert_eq!(effective_search_threads(16, long, false), 16);
        assert_eq!(effective_search_threads(16, short, true), 16);
    }
}
