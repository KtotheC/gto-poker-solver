# poker-solver — notes for Claude

- Rust workspace; Windows, toolchain `stable-x86_64-pc-windows-gnu` (no MSVC, no C compiler: avoid crates that need one).
- Cargo may not be on PATH: prefix PowerShell commands with `$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path";`.
- Always build/test with `--release` (solver code is unusably slow otherwise). Slow exhaustive tests are `#[ignore]`: `cargo test --release -- --ignored`.
- Player 0 = OOP, 1 = IP. Bet sizes in configs are percent of pot; raises are percent of the pot after calling.
- Correctness tests in `crates/solver/tests/known_solutions.rs` (closed-form river equilibrium, brute-force equity) must keep passing after any engine change.
- Plan and constraints (multiway has no Nash guarantee; preflop needs abstraction): `docs/ROADMAP.md`.
- Coding work is delegated to Sonnet subagents in parallel worktrees with non-overlapping file sets; the main session designs, reviews and merges.
