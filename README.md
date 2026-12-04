# OpusChess

OpusChess is a Rust chess engine that speaks the Universal Chess Interface
(UCI). It implements iterative deepening, alpha-beta search, transposition
tables, and parallel search.

## Build and test

```powershell
cargo test --locked
cargo build --release --locked
```

The release binary is `target/release/opus_chess.exe` on Windows.

## Use

Run the engine and communicate through standard input/output:

```powershell
.\target\release\opus_chess.exe
```

For example, send `uci`, wait for `uciok`, then use commands such as
`isready`, `position startpos`, and `go depth 8`. Supported options include
`Threads`, `Hash`, `Depth`, `Ponder`, transposition-table control, null-move
pruning, and late-move reductions.

## Tools

- `cargo run --release --bin searchdiag -- --backend uci --depth 3` prints
  search diagnostics.
- `cargo run --release --bin evaldiag -- --moves "d2d4 d7d5 c2c4 e7e6"`
  prints an evaluation breakdown.
- PowerShell helpers in `scripts/` run repeatable benchmarks and paired
  self-play. Their opening inputs are in `openings/`.

See the [short-time self-play results](docs/short-time-search.md) for an example paired comparison.

## Scope and attribution

This experimental engine is released under the [MIT License](LICENSE).

The project was developed with AI-assisted tooling. Contributors remain
responsible for reviewing, selecting, testing, and maintaining the code.

The fixtures in `openings/` are small project-maintained lists of standard
chess opening move sequences; see [FIXTURE_PROVENANCE.md](FIXTURE_PROVENANCE.md).
