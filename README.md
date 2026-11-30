# poker-solver

A GTO poker solver that runs locally. It targets **6-max / 8-max, 100bb,
preflop and postflop, including multiway pots**.

Status: the **heads-up postflop engine** works. It runs Discounted CFR with
exact card removal and is checked against closed-form and brute-force results.
Performance work, a web UI, multiway and preflop are next. See
[docs/ROADMAP.md](docs/ROADMAP.md) for the full plan and its limits.

## Build

Requires Rust (stable). Uses the GNU toolchain on Windows, so no Visual Studio is needed.

```powershell
cargo build --release
cargo test --release
```

The binary is `target/release/poker-solver.exe`.

## Use

```powershell
# size a tree without solving
.\target\release\poker-solver.exe info examples\flop_srp_btn_bb.toml

# solve and print OOP's first decision, per hand class
.\target\release\poker-solver.exe solve examples\turn_srp.toml --hands

# browse a line: actions by name/index, cards at chance nodes
.\target\release\poker-solver.exe solve examples\river_polarized.toml --line check,all-in --hands

# dump a node's per-combo strategy
.\target\release\poker-solver.exe solve examples\turn_srp.toml --line check --json out\ip_vs_check.json

# evaluate a hand
.\target\release\poker-solver.exe eval As Ks Qs Js Ts
```

## Spot config (TOML)

```toml
board = "Ks 7d 2c"            # 3, 4 or 5 cards: decides the starting street
oop_range = "22-JJ,A2s-AQs,..."
ip_range  = "22+,A2s+,..."
starting_pot = 5.5
effective_stack = 97.5
iterations = 1000
target_exploitability_pct = 0.5   # stop when below, % of pot
max_raises = 2                    # per street
allin_threshold = 0.67            # bets this big a share of the stack become all-in

[flop.ip]
bet = [33, 75]        # % of pot
raise = [60]          # % of pot after calling
allin = true
# [flop.oop], [turn.oop], [turn.ip], [river.oop], [river.ip] likewise
```

Range syntax: `AA`, `AKs`, `AKo`, `AK`, `22+`, `ATs+`, `A2s-A5s`, `AsKs`, and
weights like `AA:0.5`. Later tokens override earlier ones.

## Layout

```
crates/core     cards, hands, evaluator, ranges
crates/solver   tree builder + DCFR engine
crates/cli      poker-solver command line
examples/       ready-made spots
docs/           architecture and roadmap
```
