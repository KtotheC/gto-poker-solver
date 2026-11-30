#!/usr/bin/env python3
"""Compare our solver's strategies against a reference solution (e.g. PeakGTO).

    python tools/compare_ref.py <reference.txt> <dump_dir> [--config ours.toml]
                                [--map "check,bet30=check,bet 1.95" ...]
                                [--csv out.csv] [--top N] [--threshold 15]
    python tools/compare_ref.py --self-test

<dump_dir> is written by:  poker-solver solve cfg.toml --lines "root;check;..." --dump DIR
See tools/README.md. Standard library only.
"""
import argparse
import csv
import glob
import json
import os
import re
import sys
import tempfile

RANKS = "23456789TJQKA"
CARD_RE = re.compile(r"^[2-9TJQKA][cdhs]$")
REF_ACT_RE = re.compile(r"^(check|call|fold|allin|all-in|jam|bet|raise)(\d+(?:\.\d+)?)?$", re.I)
LINE_TOL = 8.0  # percentage points allowed when matching a reference line step to ours


# ---------------------------------------------------------------- parsing

def class_of(hand):
    """'AsKd' -> 'AKo', 'JdJc' -> 'JJ', 'AsKs' -> 'AKs'."""
    r1, s1, r2, s2 = hand[0], hand[1], hand[2], hand[3]
    if RANKS.index(r1) < RANKS.index(r2):
        r1, s1, r2, s2 = r2, s2, r1, s1
    if r1 == r2:
        return r1 + r2
    return r1 + r2 + ("s" if s1 == s2 else "o")


def parse_ref_action(name):
    """'bet30' -> ('bet', 30.0); 'check' -> ('check', None); allin aliases -> 'allin'."""
    m = REF_ACT_RE.match(name.strip())
    if not m:
        raise ValueError(f"unrecognised reference action '{name}'")
    kind = m.group(1).lower()
    if kind in ("all-in", "jam"):
        kind = "allin"
    return kind, (float(m.group(2)) if m.group(2) else None)


def parse_ref(path):
    ranges, nodes = {}, []
    with open(path, encoding="utf-8") as f:
        lines = [ln.rstrip("\n") for ln in f]
    i = 0
    while i < len(lines):
        ln = lines[i].strip()
        i += 1
        if not ln or ln.startswith("#"):
            continue
        if ln.startswith("@range"):
            _, name, rng = ln.split(None, 2)
            ranges[name] = parse_range(rng)
        elif ln.startswith("@node"):
            parts = [p.strip() for p in ln[len("@node"):].split("|")]
            line_s, player, acts, overall = parts[0], parts[1], parts[2], parts[3]
            overall = [float(x) for x in overall.replace("overall", "").strip().split(",")]
            body = ""
            while i < len(lines) and lines[i].strip() and not lines[i].lstrip().startswith(("@", "#")):
                body += " " + lines[i]
                i += 1
            classes = {}
            for tok in body.split():
                cls, vals = tok.split(":")
                classes[cls] = [float(v) for v in vals.split("/")]
            actions = [a.strip() for a in acts.split(",")]
            nodes.append({
                "line": [t.strip() for t in line_s.split(",") if t.strip() and t.strip().lower() != "root"],
                "player": player,
                "actions": actions,
                "parsed": [parse_ref_action(a) for a in actions],
                "overall": overall,
                "classes": classes,
            })
    return ranges, nodes


def parse_range(s):
    out = {}
    for tok in s.split(","):
        tok = tok.strip()
        if not tok:
            continue
        name, _, w = tok.partition(":")
        out[name] = float(w) if w else 1.0
    return out


def load_dump(dirpath):
    docs = []
    for p in sorted(glob.glob(os.path.join(dirpath, "*.json"))):
        with open(p, encoding="utf-8") as f:
            d = json.load(f)
        d["_file"] = os.path.basename(p)
        docs.append(d)
    return docs


# ---------------------------------------------------------------- matching

def norm_label(s):
    return s.lower().replace(" ", "")


def our_kind(label):
    l = label.lower()
    if l.startswith("check"):
        return "check"
    if l.startswith("call"):
        return "call"
    if l.startswith("fold"):
        return "fold"
    if l.startswith("bet"):
        return "bet"
    if l.startswith("raise"):
        return "raise"
    if l.startswith("all-in") or l.startswith("allin"):
        return "allin"
    return None


def our_line_steps(doc):
    """Non-card steps of our line as (label, kind, pct)."""
    steps = []
    for label, pct in zip(doc["line"], doc.get("line_pct", [None] * len(doc["line"]))):
        if CARD_RE.match(label):
            continue
        steps.append((label, our_kind(label), pct))
    return steps


def line_distance(ref_line, doc, override=None):
    """None if `doc` is not at the reference line, else a distance (0 = exact)."""
    steps = our_line_steps(doc)
    if override is not None:
        if len(override) != len(steps):
            return None
        for tok, (label, _, _) in zip(override, steps):
            if not norm_label(label).startswith(norm_label(tok)):
                return None
        return 0.0
    if len(ref_line) != len(steps):
        return None
    total = 0.0
    for tok, (_, kind, pct) in zip(ref_line, steps):
        rk, rp = parse_ref_action(tok)
        # a reference bet/raise may be our all-in when the sizes agree
        if rk != kind and not (kind == "allin" and rk in ("bet", "raise")):
            return None
        if rp is not None:
            if pct is None or abs(pct - rp) > LINE_TOL:
                return None
            total += abs(pct - rp)
    return total


def find_doc(node, docs, overrides):
    key = ",".join(node["line"]).lower()
    override = overrides.get(key)
    best, best_d = None, None
    for d in docs:
        dist = line_distance(node["line"], d, override)
        if dist is not None and (best_d is None or dist < best_d):
            best, best_d = d, dist
    return best


def map_actions(node, doc):
    """Pair each reference action with one of ours.

    Returns (mapping, unmatched_ours) where mapping[j] is our action index for
    reference action j (or None) and unmatched_ours lists our unpaired indices.
    """
    ours = [(our_kind(a), p) for a, p in zip(doc["actions"], doc["action_pct"])]
    mapping = [None] * len(node["parsed"])
    used = set()
    # exact kinds first
    for j, (rk, _) in enumerate(node["parsed"]):
        if rk in ("check", "call", "fold", "allin"):
            for i, (ok, _) in enumerate(ours):
                if ok == rk and i not in used:
                    mapping[j] = i
                    used.add(i)
                    break
    # sized actions: greedy nearest by pct, globally
    pairs = []
    for j, (rk, rp) in enumerate(node["parsed"]):
        if rk in ("bet", "raise") and rp is not None:
            for i, (ok, op) in enumerate(ours):
                if ok == rk and op is not None:
                    pairs.append((abs(op - rp), j, i))
                elif ok == "allin" and op is not None and abs(op - rp) <= 10.0:
                    pairs.append((abs(op - rp) + 1e-3, j, i))  # all-in doubling as a bet size
    for _, j, i in sorted(pairs):
        if mapping[j] is None and i not in used:
            mapping[j] = i
            used.add(i)
    return mapping, [i for i in range(len(ours)) if i not in used]


def aggregate(doc):
    """Per 169-class: (weight, [action frequencies in 0..100]) weighted by reach."""
    na = len(doc["actions"])
    acc = {}
    for h in doc["hands"]:
        w = h["reach"]
        if w <= 0:
            continue
        c = acc.setdefault(class_of(h["hand"]), [0.0, [0.0] * na])
        c[0] += w
        for a in range(na):
            c[1][a] += w * h["strategy"][a]
    return {k: (w, [100.0 * x / w for x in v]) for k, (w, v) in acc.items()}


# ---------------------------------------------------------------- comparison

def compare_node(node, doc):
    mapping, extra = map_actions(node, doc)
    ncol = len(node["actions"])
    has_other = bool(extra)
    cols = list(node["actions"]) + (["other"] if has_other else [])

    def to_cols(vec):
        out = [vec[m] if m is not None else 0.0 for m in mapping]
        if has_other:
            out.append(sum(vec[i] for i in extra))
        return out

    ours_overall = to_cols([100.0 * f for f in doc["frequencies"]])
    ref_overall = list(node["overall"]) + ([0.0] if has_other else [])
    agg = aggregate(doc)
    rows, missing_ours, missing_ref = [], [], []
    for cls, ref_vec in node["classes"].items():
        if cls not in agg:
            missing_ours.append(cls)
            continue
        w, ov = agg[cls]
        ref_c = list(ref_vec) + ([0.0] if has_other else [])
        ours_c = to_cols(ov)
        diffs = [o - r for o, r in zip(ours_c, ref_c)]
        rows.append({
            "class": cls, "weight": w, "ref": ref_c, "ours": ours_c, "diff": diffs,
            "maxdiff": max(abs(d) for d in diffs),
            "agree": max(range(len(cols)), key=lambda k: ref_c[k]) == max(range(len(cols)), key=lambda k: ours_c[k]),
        })
    missing_ref = [c for c in agg if c not in node["classes"]]
    tw = sum(r["weight"] for r in rows)
    mad = sum(r["weight"] * sum(abs(d) for d in r["diff"]) / len(cols) for r in rows) / tw if tw else float("nan")
    agree = 100.0 * sum(r["weight"] for r in rows if r["agree"]) / tw if tw else float("nan")
    return {
        "cols": cols, "ref_overall": ref_overall, "ours_overall": ours_overall,
        "rows": rows, "mad": mad, "agree": agree, "unmatched_ours": [doc["actions"][i] for i in extra],
        "unmatched_ref": [node["actions"][j] for j, m in enumerate(mapping) if m is None],
        "missing_ours": missing_ours, "missing_ref": missing_ref,
    }


def compare_ranges(ref_ranges, config_path):
    try:
        import tomllib
    except ImportError:
        print("(tomllib unavailable; skipping range check)")
        return
    with open(config_path, "rb") as f:
        cfg = tomllib.load(f)
    ours = [("oop_range", parse_range(cfg["oop_range"])), ("ip_range", parse_range(cfg["ip_range"]))]
    refs = list(ref_ranges.items())
    if len(refs) != 2:
        print("range check: reference has %d @range entries, expected 2" % len(refs))
        return

    def diff(a, b):
        keys = set(a) | set(b)
        return {k: (a.get(k, 0.0), b.get(k, 0.0)) for k in keys if abs(a.get(k, 0.0) - b.get(k, 0.0)) > 0.005}

    d_straight = [diff(refs[0][1], ours[0][1]), diff(refs[1][1], ours[1][1])]
    d_swapped = [diff(refs[0][1], ours[1][1]), diff(refs[1][1], ours[0][1])]
    if sum(map(len, d_swapped)) < sum(map(len, d_straight)):
        pairing, ds = [(refs[0][0], ours[1][0]), (refs[1][0], ours[0][0])], d_swapped
    else:
        pairing, ds = [(refs[0][0], ours[0][0]), (refs[1][0], ours[1][0])], d_straight
    print("== Range check (reference @range vs config) ==")
    for (rn, on), d in zip(pairing, ds):
        if not d:
            print(f"  {rn} == {on}: identical ({len(ref_ranges[rn])} classes)")
        else:
            print(f"  {rn} vs {on}: {len(d)} classes differ")
            for k, (a, b) in sorted(d.items())[:20]:
                print(f"    {k}: ref {a:g} config {b:g}")
    print()


# ---------------------------------------------------------------- output

def print_report(node, doc, res, threshold, top):
    print("=" * 78)
    print(f"node: {','.join(node['line']) or 'root'}   player {node['player']}   "
          f"(ours: {' > '.join(doc['line']) or 'root'}  [{doc['_file']}], pot {doc['pot']:.2f})")
    if res["unmatched_ref"]:
        print(f"  reference actions with no counterpart in ours (ours = 0): {', '.join(res['unmatched_ref'])}")
    if res["unmatched_ours"]:
        print(f"  our actions not in the reference (folded into 'other'): {', '.join(res['unmatched_ours'])}")
    cols = res["cols"]
    w = max(8, max(len(c) for c in cols) + 1)
    print("\n  overall frequency (%)")
    print("  " + " " * 6 + "".join(f"{c:>{w}}" for c in cols))
    for label, vec in (("ref", res["ref_overall"]), ("ours", res["ours_overall"]),
                       ("diff", [o - r for o, r in zip(res["ours_overall"], res["ref_overall"])])):
        print(f"  {label:<6}" + "".join(f"{v:>{w}.1f}" for v in vec))
    print(f"\n  per class (ref/ours pct), sorted by range weight; * = max diff > {threshold:g}")
    cw = max(9, max(len(c) for c in cols) + 4)
    print(f"  {'class':<6}{'weight':>8}" + "".join(f"{c:>{cw}}" for c in cols) + f"{'maxdiff':>9}")
    rows = sorted(res["rows"], key=lambda r: -r["weight"])
    if top:
        rows = rows[:top]
    for r in rows:
        cells = "".join(f"{('%.0f/%.0f' % (a, b)):>{cw}}" for a, b in zip(r["ref"], r["ours"]))
        flag = " *" if r["maxdiff"] > threshold else ""
        print(f"  {r['class']:<6}{r['weight']:>8.3f}{cells}{r['maxdiff']:>9.1f}{flag}")
    if res["missing_ours"]:
        print(f"\n  in reference but absent from ours: {' '.join(res['missing_ours'])}")
    if res["missing_ref"]:
        print(f"\n  in ours but absent from reference: {' '.join(res['missing_ref'])}")
    print(f"\n  SUMMARY  range-weighted mean abs diff: {res['mad']:.2f} pts   "
          f"primary action agrees on {res['agree']:.1f}% of range   "
          f"({sum(1 for r in res['rows'] if r['maxdiff'] > threshold)} of {len(res['rows'])} classes differ by >{threshold:g})")
    ev = doc.get("ev")
    if ev:
        print(f"  ours: EV OOP {ev['oop']:.3f} / IP {ev['ip']:.3f}, exploitability {doc['exploitability_pct']:.4f}% pot")
    print()


def run(args):
    ref_ranges, nodes = parse_ref(args.reference)
    docs = load_dump(args.dump_dir)
    overrides = {}
    for m in args.map or []:
        k, _, v = m.partition("=")
        overrides[k.strip().lower().replace(" ", "")] = [t.strip() for t in v.split(",") if t.strip()]
    if args.config:
        compare_ranges(ref_ranges, args.config)
    csv_rows, summaries = [], []
    for node in nodes:
        doc = find_doc(node, docs, overrides)
        name = ",".join(node["line"]) or "root"
        if doc is None:
            print(f"== node {name}: no matching dump in {args.dump_dir} (skipped)\n")
            continue
        res = compare_node(node, doc)
        print_report(node, doc, res, args.threshold, args.top)
        summaries.append((name, res["mad"], res["agree"]))
        for r in res["rows"]:
            for c, rv, ov in zip(res["cols"], r["ref"], r["ours"]):
                csv_rows.append([name, r["class"], f"{r['weight']:.6f}", c, f"{rv:.2f}", f"{ov:.2f}", f"{ov - rv:.2f}"])
    if not summaries:
        print(
            f"No solver dumps matched any reference node in '{args.dump_dir}'.\n"
            "Run the solve with --dump first and wait for it to finish (it writes the JSON files at the end)."
        )
        return 1
    print("== Summary ==")
    print(f"  {'node':<28}{'mean|diff| pts':>16}{'primary agree %':>18}")
    for n, m, a in summaries:
        print(f"  {n:<28}{m:>16.2f}{a:>18.1f}")
    if args.csv:
        parent = os.path.dirname(os.path.abspath(args.csv))
        os.makedirs(parent, exist_ok=True)
        with open(args.csv, "w", newline="", encoding="utf-8") as f:
            wr = csv.writer(f)
            wr.writerow(["node", "class", "weight", "action", "ref", "ours", "diff"])
            wr.writerows(csv_rows)
        print(f"wrote {args.csv}")
    return 0


# ---------------------------------------------------------------- self test

def _hand(h, reach, strat):
    return {"hand": h, "reach": reach, "strategy": strat}


def _doc(line, line_pct, player, actions, pcts, hands):
    na = len(actions)
    tot = sum(h["reach"] for h in hands)
    freqs = [sum(h["reach"] * h["strategy"][a] for h in hands) / tot for a in range(na)]
    return {"line": line, "line_pct": line_pct, "player": player, "actions": actions, "action_pct": pcts,
            "frequencies": freqs, "pot": 10.0, "to_call": 0.0, "starting_pot": 10.0,
            "ev": {"oop": 1.0, "ip": 2.0}, "exploitability_pct": 0.01, "hands": hands, "board": []}


def self_test():
    tmp = tempfile.mkdtemp(prefix="compare_ref_test_")
    # Ours: IP root with Check / Bet 5.00 (50%) / All-in 20.00 (200%).
    # AA: 4 combos suited-agnostic; KK 2 combos reach 0.5 each; 76s one combo.
    hands = [
        _hand("AsAh", 1.0, [0.0, 1.0, 0.0]),
        _hand("AdAc", 1.0, [0.0, 1.0, 0.0]),
        _hand("KsKh", 0.5, [0.5, 0.5, 0.0]),
        _hand("7s6s", 1.0, [1.0, 0.0, 0.0]),
    ]
    root = _doc([], [], "IP", ["Check", "Bet 5.00", "All-in 20.00"], [None, 50.0, 200.0], hands)
    # facing the bet: Fold / Call / Raise to 20 (all-in)
    hands2 = [_hand("QsQh", 1.0, [0.0, 1.0, 0.0]), _hand("5s4s", 2.0, [1.0, 0.0, 0.0])]
    facing = _doc(["Bet 5.00"], [50.0], "OOP", ["Fold", "Call", "All-in 20.00"], [None, None, 300.0], hands2)
    for name, d in (("root", root), ("bet", facing)):
        with open(os.path.join(tmp, name + ".json"), "w") as f:
            json.dump(d, f)

    ok = True

    def check(cond, msg):
        nonlocal ok
        print(("PASS " if cond else "FAIL ") + msg)
        ok = ok and cond

    ref = os.path.join(tmp, "ref.txt")
    with open(ref, "w") as f:
        f.write("@node  | IP | check,bet50 | overall 40.0,60.0\n")  # empty line == root
        f.write("AA:0/100 KK:50/50 76s:100/0\n")
        f.write("@node bet50 | OOP | fold,call | overall 66.7,33.3\n")
        f.write("QQ:0/100 54s:100/0\n")
    _, nodes = parse_ref(ref)
    docs = load_dump(tmp)
    check(len(nodes) == 2 and nodes[0]["line"] == [], "reference parsing (empty line = root)")
    d0 = find_doc(nodes[0], docs, {})
    d1 = find_doc(nodes[1], docs, {})
    check(d0 is not None and d0["line"] == [] and d1 is not None and d1["line"] == ["Bet 5.00"], "line matching by kind and size")

    # identical -> 0 diff. Our all-in is an extra action (folded into 'other', frequency 0 here).
    r0 = compare_node(nodes[0], d0)
    check(r0["unmatched_ours"] == ["All-in 20.00"], "unmatched all-in reported")
    check(abs(r0["mad"]) < 1e-9 and abs(r0["agree"] - 100.0) < 1e-9, "identical strategy -> 0 diff, 100% agree")
    r1 = compare_node(nodes[1], d1)
    check(abs(r1["mad"]) < 1e-9, "second node identical -> 0 diff")

    # perturbed: AA ref bets 80% instead of 100% -> diff vector (+0 check?, ...) per class
    # ours AA = 0/100/0(other); ref 20/80 -> diffs -20, +20, 0 -> mean over 3 cols = 13.333
    # AA weight 2.0, KK 1.0 (2 combos * 0.5 -> only one combo listed: 0.5), 76s 1.0; total 3.5
    with open(ref, "w") as f:
        f.write("@node  | IP | check,bet50 | overall 40.0,60.0\n")
        f.write("AA:20/80 KK:50/50 76s:100/0\n")
    _, nodes = parse_ref(ref)
    r = compare_node(nodes[0], d0)
    expect = (2.0 * (40.0 / 3)) / 3.5
    check(abs(r["mad"] - expect) < 1e-6, "perturbation -> known weighted mean abs diff (%.4f)" % r["mad"])
    check(abs(r["agree"] - 100.0) < 1e-9, "primary action still agrees")
    check(any(x["class"] == "AA" and abs(x["maxdiff"] - 20.0) < 1e-9 for x in r["rows"]), "AA max diff is 20")
    # flip primary action of 76s
    with open(ref, "w") as f:
        f.write("@node  | IP | check,bet50 | overall 40.0,60.0\n")
        f.write("AA:0/100 KK:50/50 76s:0/100\n")
    _, nodes = parse_ref(ref)
    r = compare_node(nodes[0], d0)
    check(abs(r["agree"] - 100.0 * 2.5 / 3.5) < 1e-6, "primary agreement weighted by range (%.2f%%)" % r["agree"])
    # class_of
    check(class_of("AsKd") == "AKo" and class_of("KsAs") == "AKs" and class_of("7c7d") == "77", "class names")
    print("SELF-TEST " + ("OK" if ok else "FAILED"))
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("reference", nargs="?")
    ap.add_argument("dump_dir", nargs="?")
    ap.add_argument("--map", action="append", help='"ref,line=our,labels" override for line matching')
    ap.add_argument("--csv")
    ap.add_argument("--config", help="our TOML config; sanity-check its ranges against the reference")
    ap.add_argument("--threshold", type=float, default=15.0)
    ap.add_argument("--top", type=int, default=0, help="only print the N heaviest classes per node")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        sys.exit(self_test())
    if not args.reference or not args.dump_dir:
        ap.error("reference and dump_dir are required")
    sys.exit(run(args))


if __name__ == "__main__":
    main()
