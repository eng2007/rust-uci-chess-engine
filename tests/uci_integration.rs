use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

struct EngineProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl EngineProcess {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_opus_chess"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("engine binary should start");

        let stdin = child.stdin.take().expect("stdin should be piped");
        let stdout = child.stdout.take().expect("stdout should be piped");

        EngineProcess {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        }
    }

    fn send(&mut self, command: &str) {
        writeln!(self.stdin, "{command}").expect("command should be written");
        self.stdin.flush().expect("stdin should flush");
    }

    fn read_until<F>(&mut self, timeout: Duration, mut predicate: F) -> Option<String>
    where
        F: FnMut(&str) -> bool,
    {
        let deadline = Instant::now() + timeout;
        let mut line = String::new();

        while Instant::now() < deadline {
            line.clear();
            if self.stdout.read_line(&mut line).ok()? == 0 {
                thread::sleep(Duration::from_millis(10));
                continue;
            }

            let trimmed = line.trim().to_string();
            if predicate(&trimmed) {
                return Some(trimmed);
            }
        }

        None
    }

    fn shutdown(mut self) {
        self.send("quit");
        let _ = self.child.wait();
    }
}

fn handshake(engine: &mut EngineProcess) {
    engine.send("uci");
    assert!(engine.read_until(Duration::from_secs(2), |line| line == "uciok").is_some());

    engine.send("isready");
    assert!(engine.read_until(Duration::from_secs(2), |line| line == "readyok").is_some());
}

#[test]
fn engine_reports_only_active_search_options() {
    let mut engine = EngineProcess::spawn();

    engine.send("uci");
    let mut option_lines = Vec::new();
    while let Some(line) = engine.read_until(Duration::from_secs(2), |line| {
        line.starts_with("option name ") || line == "uciok"
    }) {
        if line == "uciok" {
            break;
        }
        option_lines.push(line);
    }

    let options = option_lines.join("\n");
    for active in [
        "UseTranspositionTable",
        "UseNullMove",
        "UseLMR",
        "Contempt",
        "RootIdRerank",
        "RootIdRerankMoves",
        "RootIdRerankMargin",
        "RootIdRerankMinDepth",
    ] {
        assert!(options.contains(active), "missing active option {active}");
    }

    for inactive in [
        "UseIID",
        "UseRazoring",
        "UseReverseFutility",
        "UseLMP",
        "UseProbcut",
        "UseSingularExtensions",
        "UseCountermove",
    ] {
        assert!(!options.contains(inactive), "inactive option {inactive} should not be advertised");
    }

    engine.shutdown();
}

#[test]
fn engine_honors_movetime_limit() {
    let mut engine = EngineProcess::spawn();

    handshake(&mut engine);

    engine.send("position startpos");

    let start = Instant::now();
    engine.send("go movetime 200");
    let bestmove = engine.read_until(Duration::from_secs(3), |line| line.starts_with("bestmove "));
    let elapsed = start.elapsed();

    assert!(bestmove.is_some(), "engine should return bestmove for movetime");
    assert!(elapsed >= Duration::from_millis(100), "search returned too quickly: {elapsed:?}");
    assert!(elapsed <= Duration::from_secs(2), "search exceeded reasonable movetime window: {elapsed:?}");

    engine.shutdown();
}

#[test]
fn engine_stop_interrupts_infinite_search() {
    let mut engine = EngineProcess::spawn();

    handshake(&mut engine);

    engine.send("position startpos");
    engine.send("go infinite");
    thread::sleep(Duration::from_millis(150));

    let stop_started = Instant::now();
    engine.send("stop");
    let bestmove = engine.read_until(Duration::from_secs(2), |line| line.starts_with("bestmove "));
    let elapsed = stop_started.elapsed();

    assert!(bestmove.is_some(), "engine should emit bestmove after stop");
    assert!(elapsed <= Duration::from_secs(1), "stop should respond promptly, got {elapsed:?}");

    engine.shutdown();
}

#[test]
fn engine_handles_clock_based_time_control() {
    let mut engine = EngineProcess::spawn();

    handshake(&mut engine);

    engine.send("position startpos");

    let start = Instant::now();
    engine.send("go wtime 1000 btime 1000 winc 0 binc 0 movestogo 10");
    let bestmove = engine.read_until(Duration::from_secs(3), |line| line.starts_with("bestmove "));
    let elapsed = start.elapsed();

    assert!(bestmove.is_some(), "engine should return bestmove under clock-based control");
    assert!(elapsed <= Duration::from_secs(2), "clock-based search exceeded reasonable bound: {elapsed:?}");

    engine.shutdown();
}

#[test]
fn engine_handles_repeated_stop_and_restart_cycles() {
    let mut engine = EngineProcess::spawn();
    handshake(&mut engine);

    for _ in 0..3 {
        engine.send("position startpos");
        engine.send("go infinite");
        thread::sleep(Duration::from_millis(150));

        let stop_started = Instant::now();
        engine.send("stop");
        let bestmove = engine.read_until(Duration::from_secs(2), |line| line.starts_with("bestmove "));
        let stop_elapsed = stop_started.elapsed();

        assert!(bestmove.is_some(), "engine should emit bestmove after stop");
        assert!(stop_elapsed <= Duration::from_secs(1), "stop should stay responsive across repeated runs, got {stop_elapsed:?}");

        engine.send("isready");
        assert!(
            engine.read_until(Duration::from_secs(2), |line| line == "readyok").is_some(),
            "engine should remain ready after an interrupted search"
        );

        let start = Instant::now();
        engine.send("go movetime 120");
        let bestmove = engine.read_until(Duration::from_secs(2), |line| line.starts_with("bestmove "));
        let elapsed = start.elapsed();

        assert!(bestmove.is_some(), "engine should start a new timed search after stop");
        assert!(elapsed <= Duration::from_secs(1), "timed restart should finish promptly, got {elapsed:?}");
    }

    engine.shutdown();
}

#[test]
fn engine_ponderhit_converts_ponder_search_into_timed_search() {
    let mut engine = EngineProcess::spawn();
    handshake(&mut engine);

    engine.send("position startpos");
    engine.send("go ponder wtime 800 btime 800 winc 200 binc 200");

    let early_bestmove = engine.read_until(Duration::from_millis(250), |line| line.starts_with("bestmove "));
    assert!(early_bestmove.is_none(), "ponder search should not finish before ponderhit");

    engine.send("ponderhit");
    let bestmove = engine.read_until(Duration::from_secs(2), |line| line.starts_with("bestmove "));
    assert!(bestmove.is_some(), "engine should finish ponder search after ponderhit");

    engine.shutdown();
}

#[test]
fn engine_reports_ponder_move_in_bestmove() {
    let mut engine = EngineProcess::spawn();
    handshake(&mut engine);

    engine.send("position startpos");
    engine.send("go depth 4");

    let bestmove = engine.read_until(Duration::from_secs(3), |line| line.starts_with("bestmove "));
    let bestmove = bestmove.expect("engine should produce bestmove");

    assert!(bestmove.contains(" ponder "), "bestmove should include ponder move, got: {bestmove}");

    engine.shutdown();
}

#[test]
fn engine_depth_search_emits_info_and_bestmove() {
    let mut engine = EngineProcess::spawn();
    handshake(&mut engine);

    engine.send("position startpos");
    engine.send("go depth 3");

    let info = engine.read_until(Duration::from_secs(3), |line| line.starts_with("info depth "));
    let bestmove = engine.read_until(Duration::from_secs(3), |line| line.starts_with("bestmove "));

    assert!(info.is_some(), "engine should emit iterative info for depth search");
    assert!(bestmove.is_some(), "engine should emit bestmove after depth-limited search");

    engine.shutdown();
}

#[test]
fn engine_bench_buckets_reports_comparison() {
    let mut engine = EngineProcess::spawn();
    handshake(&mut engine);

    engine.send("setoption name Threads value 4");
    engine.send("isready");
    assert!(engine.read_until(Duration::from_secs(2), |line| line == "readyok").is_some());

    engine.send("bench buckets");

    let two_way = engine.read_until(Duration::from_secs(10), |line| line.contains("TT buckets=2:"));
    let four_way = engine.read_until(Duration::from_secs(10), |line| line.contains("TT buckets=4:"));
    let comparison = engine.read_until(Duration::from_secs(10), |line| line.contains("TT bucket comparison:"));

    assert!(two_way.is_some(), "bench buckets should report 2-way result");
    let four_way = four_way.expect("bench buckets should report 4-way result");
    assert!(
        four_way.contains("tt_cutoffs ")
            && four_way.contains("null_cutoffs ")
            && four_way.contains("futility_prunes ")
            && four_way.contains("lmr_reductions ")
            && four_way.contains("lmr_researches "),
        "bench buckets should report pruning counters: {four_way}"
    );
    assert!(comparison.is_some(), "bench buckets should report recommendation line");

    engine.shutdown();
}

#[test]
fn engine_eval_reports_component_breakdown() {
    let mut engine = EngineProcess::spawn();
    handshake(&mut engine);

    engine.send("position startpos");
    engine.send("eval");

    let summary = engine.read_until(Duration::from_secs(2), |line| line.starts_with("Eval phase="));
    let material = engine.read_until(Duration::from_secs(2), |line| line.starts_with("Eval material_pst "));
    let king = engine.read_until(Duration::from_secs(2), |line| line.starts_with("Eval king_safety "));
    let positional = engine.read_until(Duration::from_secs(2), |line| line.starts_with("Eval positional "));

    assert!(summary.is_some(), "eval should report summary line");
    assert!(material.is_some(), "eval should report material term");
    assert!(king.is_some(), "eval should report king safety term");
    assert!(positional.is_some(), "eval should report positional term");

    engine.shutdown();
}
