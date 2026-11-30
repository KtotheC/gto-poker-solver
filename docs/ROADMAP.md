# Architecture & roadmap

Goal: a GTO solver that runs on one PC (reference box: i7-10700K 8C/16T,
32 GB RAM, RTX 2080 Ti 11 GB) for **6-max and 8-max, 100bb, preflop and
postflop, heads-up and multiway pots**.

## Honest constraints (read this first)

- **Heads-up postflop** is a two-player zero-sum game. CFR converges to a Nash
  equilibrium and exploitability is a precise quality measure. Commercial-grade
  results on a PC are realistic: flop trees with 2–3 sizes per street fit in
  2–10 GB and should solve in minutes once optimised.
- **Multiway (3+ players)** is not zero-sum between two sides. CFR has no Nash
  guarantee there and exploitability is no longer a single well-defined number.
  In practice (Pluribus, MonkerSolver-style tools) CFR strategies for 3+
  players are still very strong. We will report per-player best-response gain
  ("how much could one player win by deviating") as the quality metric.
- **Full 6-max/8-max preflop with exact postflop play is out of reach of any
  PC.** Every serious tool abstracts something: postflop card buckets, a reduced
  bet menu, or a postflop model in place of a full solve. Our plan: a
  **preflop blueprint** with abstraction, then **exact postflop re-solves** of
  the spots that blueprint reaches (heads-up pots exactly, 3-way pots with small
  trees).
- 3-way postflop range-vs-range solving costs much more than HU: memory and
  compute scale with the hands of all three players at every terminal. A 3-way
  flop is feasible with tight bet menus. 4+-way flops need sampling (MCCFR) and
  bucketing.

## Crates

| crate | role | status |
|---|---|---|
| `ps-core` | cards, hands, 5–7 card evaluator, range parser | done, verified on all 133,784,560 7-card hands |
| `ps-solver` | HU postflop tree builder + vectorised DCFR, exploitability, node queries | v0 done (correct; being optimised) |
| `ps-cli` | `poker-solver solve/info/eval` | v0 done |
| `ps-equity` | N-player equity (exact + Monte Carlo), 169 classes, 1755 canonical flops, preflop equity table | in progress |
| `ps-server` + `web/` | local HTTP API + React UI: spot setup, range painter, live solve, strategy grid | in progress |
| `ps-multiway` | N-player postflop engine | planned (M4) |
| `ps-preflop` | 6/8-max preflop blueprint (MCCFR + abstraction) | planned (M5) |

## Engine design (ps-solver)

- **Tree**: explicit nodes. Decision nodes store `regrets` and `strat_sum` as
  `[action][hand]` f32. Chance nodes have one child per card. Showdown
  terminals point at a shared, strength-sorted table per 5-card board.
- **Algorithm**: Discounted CFR (α=1.5, β=0, γ=2), alternating updates,
  vectorised over all hands of each player.
- **Card removal**: exact. Chance nodes zero out blocked hands and divide by
  `(deck_left - 4)`. Fold and showdown values use inclusion–exclusion over the
  52 per-card reach sums, so a showdown costs O(n) after the pre-sort.
- **Quality**: `exploitability = (BR_oop + BR_ip - pot) / 2`, reported as % of
  the starting pot.
- **Numerics**: flush-to-zero/denormals-are-zero on every solver thread
  (without it DCFR's decaying regrets fall into slow denormal maths).

## Milestones

### M1 — HU postflop engine ✅ (v0)
Evaluator, ranges, tree builder with per-street/per-player bet menus,
DCFR, exploitability, CLI, closed-form + brute-force tests.

### M2 — Performance & memory
- Allocation-free traversal, SIMD-friendly loops, zero-reach pruning,
  parallelism tuning.
- Suit isomorphism at chance nodes (monotone/two-tone/paired boards
  shrink a lot).
- Compressed storage (u16/i16 quantised regrets + strategy) to cut memory
  in half or more.
- Target: BTN-vs-BB SRP flop with 2 IP sizes, 1–2 sizes on later streets,
  under 0.5% pot exploitability in ≤ 5 minutes.
- Optional: CUDA path for terminal evaluation on the 2080 Ti.

### M3 — Desktop-quality UI
Range painter, presets, live convergence chart, node browser, 13×13
strategy grid, per-combo EV, aggregate reports across many flops (the 1755
canonical flops, or a weighted subset).

### M4 — Multiway postflop (3-way, then N)
- Generalise the engine to N players: N reach vectors, per-player regrets,
  pots with side pots (stacks differ in real multiway spots).
- 3-way terminals: showdown values for one player need the joint reach of
  the other two. Use sorted sweeps per opponent pair with card removal. Budget
  carefully: this is where multiway gets expensive.
- Sampled variants (external-sampling MCCFR over chance and/or opponent
  hands) for bigger trees.
- Metric: per-player best-response gain.

### M5 — Preflop 6-max / 8-max 100bb
- Game: full preflop betting with configurable open / 3-bet / 4-bet / jam
  sizes per position (6-max: UTG HJ CO BTN SB BB; 8-max adds UTG+1, LJ),
  antes/straddle optional.
- Postflop model options, from cheap to faithful:
  1. **Equity-realisation model**: pot × equity × realisation factor
     (position- and SPR-dependent). Fast; good enough for first charts.
  2. **Abstracted postflop**: card buckets (k-means on equity distributions
     / EMD per street, using `ps-equity`). Solve preflop + bucketed postflop
     with external-sampling MCCFR (Pluribus-style blueprint). Runs for hours
     to days on 16 threads; checkpoint to disk.
  3. **Blueprint + exact re-solve**: take the blueprint's ranges into any
     flop and re-solve exactly with `ps-solver` (HU) or `ps-multiway`
     (3-way).
- Output: 13×13 charts per position/action, exported to JSON/CSV/the UI.

### M6 — Study tools
Spot library, aggregate flop reports, node locking, compare-my-play
(hand history import → deviations from strategy).

## Reference numbers (v0, before M2)

| spot | tree | memory | speed |
|---|---|---|---|
| river polarised toy | 3 decisions | ~0 | 600 iters in 2 ms, 0.02% pot |
| turn SRP (examples/turn_srp.toml) | 5.8k decisions | 18 MB | ~55 ms/iter, 0.28% pot at 275 iters |
| flop SRP BTN v BB | 564k decisions | 4.7 GB | ~8–10 s/iter (M2 target ≪ 1 s) |
