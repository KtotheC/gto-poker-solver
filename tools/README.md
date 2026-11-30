# tools

## compare_ref.py - compare our strategies with a reference solver (PeakGTO)

Stdlib-only Python 3.11+ (uses `tomllib` for the optional range check).

### 1. Solve once and dump every node the reference covers

```
poker-solver solve CONFIG.toml --lines "LINE1;LINE2;..." --dump DIR
```

`--dump` writes one JSON per line into DIR after a single solve
(`root.json`, `check.json`, `check_bet-1.95.json`, ...). `--line` may also be
repeated. `root` or an empty string means the root node. Each JSON holds the
node's per-combo strategy and reach plus `line` / `line_pct` (the labels and
pot-percentage sizes on the way there), `pot`, `to_call`, `action_pct`,
overall `ev`, and the final `exploitability_pct`. The old single
`--line ... --json FILE` still works.

### 2. Compare

```
python tools/compare_ref.py REFERENCE.txt DIR [--config CONFIG.toml]
       [--map "check,bet30=check,bet 1.95" ...] [--csv out.csv] [--top N] [--threshold 15]
```

Reference actions are matched to ours by kind (check/call/fold/bet/raise/allin),
sized actions by the nearest size in % of pot (bet = amount / pot, raise =
(raise_to - to_call) / (pot + to_call)). Our all-in can stand in for a
reference bet/raise of similar size. Actions of ours with no reference
counterpart are folded into an `other` column; reference actions with no
counterpart show 0 for ours. Reference lines are matched to dump files the
same way (sizes within 8 points); `--map` forces a mapping explicitly (our
side is a comma list of label prefixes).

Per node it prints overall frequencies (ref / ours / diff), a per-class table
sorted by range weight (ref/ours, max diff, `*` over the threshold), the
range-weighted mean absolute difference in points, and the % of range whose
primary action agrees.

### Self-test and example

```
python tools/compare_ref.py --self-test

poker-solver solve examples/river_polarized.toml --lines "root;check;check,all-in" --dump out/river
python tools/compare_ref.py tools/testdata/river_polarized_ref.txt out/river --config examples/river_polarized.toml
```

### The real Peak comparison (about 6.2 GB, long solve)

The reference and config live outside git (third-party data):
`data/peak/ks7d2c_srp_btn_bb.txt` and `data/peak/ks7d2c_ours.toml`.

```
poker-solver info data/peak/ks7d2c_ours.toml     # tree size / memory check only
poker-solver solve data/peak/ks7d2c_ours.toml --lines "check;check,bet 1.95;check,bet 4.55" --dump out/peak
python tools/compare_ref.py data/peak/ks7d2c_srp_btn_bb.txt out/peak --config data/peak/ks7d2c_ours.toml --csv out/peak.csv
```

(1.95 = 30% and 4.55 = 70% of the 6.5 pot. OOP only checks at the root in our
tree, so `check` is the BTN node.)
