use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Instant;

use ps_core::{cards_mask, category, class_name, evaluate, parse_card, parse_cards};
use ps_solver::{Action, NodeInfo, Solver, SolverConfig};

const USAGE: &str = "\
poker-solver — heads-up postflop GTO solver

USAGE:
  poker-solver solve <config.toml> [options]
  poker-solver info  <config.toml>            tree size and memory, no solving
  poker-solver eval  <5-7 cards>              evaluate a hand, e.g. \"As Ks Qs Js Ts\"
  poker-solver equity <spec1> <spec2> [<spec3>...] [--board Ks7d2c] [--dead \"..\"]
                      [--samples N] [--exact]  equity for 2-9 players; each spec is a
                      hand (AsKs) or a range (\"QQ+,AK\")

SOLVE OPTIONS:
  --iters N        max iterations (overrides config)
  --target PCT     stop at this exploitability, % of pot (overrides config)
  --line A,B,...   node to show after solving: action names or indices,
                   and cards at chance nodes, e.g. --line check,bet,call,Ah
                   (repeatable; the first one is printed)
  --lines \"L1;L2\"  several --line values separated by ';' (\"root\" or empty = root)
  --hands          print the strategy per hand class at that node
  --json FILE      write the (first) node's per-combo strategy to FILE
  --dump DIR       after ONE solve, write one JSON per line into DIR
                   (root.json, check.json, check_bet-1.95.json, ...)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "solve" | "info" => {
            let path = args.get(1).ok_or("missing config file")?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let mut cfg = SolverConfig::from_toml(&text)?;
            let opts = parse_opts(&args[2..])?;
            if let Some(i) = opts.iters {
                cfg.iterations = i;
            }
            if let Some(t) = opts.target {
                cfg.target_exploitability_pct = t;
            }
            if let Some(n) = cfg.threads {
                rayon::ThreadPoolBuilder::new().num_threads(n).build_global().map_err(|e| e.to_string())?;
            }
            solve(&cfg, &opts, cmd == "info")
        }
        "eval" => {
            let cards = parse_cards(&args[1..].join(" "))?;
            if !(5..=7).contains(&cards.len()) {
                return Err("eval needs 5 to 7 cards".into());
            }
            let s = evaluate(cards_mask(&cards));
            println!("{:?}  (strength {s})", category(s));
            Ok(())
        }
        "equity" => equity_cmd(&args[1..]),
        _ => {
            print!("{USAGE}");
            Ok(())
        }
    }
}

fn equity_cmd(args: &[String]) -> Result<(), String> {
    let mut specs: Vec<&str> = Vec::new();
    let mut board = Vec::new();
    let mut dead = Vec::new();
    let mut cfg = ps_equity::EquityConfig::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--board" => board = parse_cards(&val()?)?,
            "--dead" => dead = parse_cards(&val()?)?,
            "--samples" => cfg.samples = val()?.parse().map_err(|_| "bad --samples")?,
            "--exact" => cfg.force_exact = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            s => specs.push(s),
        }
    }
    let players = specs.iter().map(|s| ps_equity::parse_player(s)).collect::<Result<Vec<_>, _>>()?;
    let t0 = Instant::now();
    let r = ps_equity::equity(&players, &board, &dead, &cfg)?;
    for (i, spec) in specs.iter().enumerate() {
        if r.exact {
            println!("player {} {:<20} {:>7.3}%", i + 1, spec, r.equity[i] * 100.0);
        } else {
            println!("player {} {:<20} {:>7.3}% ± {:.3}%", i + 1, spec, r.equity[i] * 100.0, r.std_err[i] * 100.0);
        }
    }
    let mode = if r.exact { "exact".to_string() } else { format!("Monte Carlo, {} samples", r.work) };
    println!("({mode}, {:.2?})", t0.elapsed());
    Ok(())
}

#[derive(Default)]
struct Opts {
    iters: Option<u32>,
    target: Option<f32>,
    lines: Vec<Vec<String>>,
    hands: bool,
    dump: Option<String>,
    json: Option<String>,
}

fn parse_opts(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--iters" => o.iters = Some(val()?.parse().map_err(|_| "bad --iters")?),
            "--target" => o.target = Some(val()?.parse().map_err(|_| "bad --target")?),
            "--line" => o.lines.push(split_line(&val()?)),
            "--lines" => o.lines.extend(val()?.split(';').map(split_line)),
            "--dump" => o.dump = Some(val()?),
            "--hands" => o.hands = true,
            "--json" => o.json = Some(val()?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(o)
}

fn split_line(s: &str) -> Vec<String> {
    s.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("root"))
        .collect()
}

fn solve(cfg: &SolverConfig, opts: &Opts, info_only: bool) -> Result<(), String> {
    let t0 = Instant::now();
    let mut s = Solver::new(cfg)?;
    let st = s.stats;
    let gb = s.memory_bytes() as f64 / 1e9;
    println!(
        "board {}  |  OOP {} combos, IP {} combos  |  pot {}  stack {}",
        s.board.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" "),
        s.hands(0).len(),
        s.hands(1).len(),
        cfg.starting_pot,
        cfg.effective_stack
    );
    println!(
        "tree: {} decision, {} chance, {} terminal nodes  |  storage {:.3} GB  |  built in {:.2?}",
        st.action_nodes,
        st.chance_nodes,
        st.terminal_nodes,
        gb,
        t0.elapsed()
    );
    if info_only {
        return Ok(());
    }
    if gb > cfg.max_memory_gb as f64 {
        return Err(format!(
            "tree needs {gb:.2} GB, over max_memory_gb = {}; trim bet sizes or raise the limit",
            cfg.max_memory_gb
        ));
    }

    let t1 = Instant::now();
    s.allocate();
    let every = cfg.check_every.max(1);
    let mut last = f32::NAN;
    for i in 1..=cfg.iterations {
        s.iterate();
        if i % every == 0 || i == cfg.iterations {
            last = s.exploitability_pct();
            println!("iter {i:>6}  exploitability {last:>8.4}% pot  ({:.1?})", t1.elapsed());
            if last <= cfg.target_exploitability_pct {
                break;
            }
        }
    }
    let ev = s.expected_values();
    println!(
        "done: {} iterations, {:.4}% pot exploitable, EV OOP {:.3} / IP {:.3}, {:.1?}",
        s.iteration,
        last,
        ev[0],
        ev[1],
        t1.elapsed()
    );

    let mut lines = opts.lines.clone();
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    let run = RunInfo { starting_pot: cfg.starting_pot, ev, exploitability_pct: last };
    let path = resolve_line(&s, &lines[0])?;
    let node = s.node_info(&path)?;
    print_node(&node, opts.hands);
    if let Some(file) = &opts.json {
        let ctx = path_context(&s, cfg, &path)?;
        write_json(&node, &ctx, &run, file)?;
        println!("wrote {file}");
    }
    if let Some(dir) = &opts.dump {
        std::fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
        println!();
        for l in &lines {
            let path = resolve_line(&s, l)?;
            let node = s.node_info(&path)?;
            let ctx = path_context(&s, cfg, &path)?;
            let name = if ctx.labels.is_empty() {
                "root".to_string()
            } else {
                ctx.labels.iter().map(|x| sanitize(x)).collect::<Vec<_>>().join("_")
            };
            let file = std::path::Path::new(dir).join(format!("{name}.json"));
            let file = file.to_string_lossy().to_string();
            write_json(&node, &ctx, &run, &file)?;
            println!("wrote {file}");
        }
    }
    Ok(())
}

fn sanitize(label: &str) -> String {
    label
        .to_lowercase()
        .chars()
        .map(|c| if c == ' ' { '-' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.')
        .collect()
}

struct RunInfo {
    starting_pot: f32,
    ev: [f32; 2],
    exploitability_pct: f32,
}

/// Where a node sits in the tree: the action labels taken to get there, the
/// size of each in % of pot, and the pot / amount to call at the node itself.
struct PathContext {
    labels: Vec<String>,
    pcts: Vec<Option<f32>>,
    pot: f32,
    to_call: f32,
    action_pcts: Vec<Option<f32>>,
}

/// Size of an action in % of pot: a bet is amount / pot; a raise is the
/// increment over the call as a fraction of the pot after calling.
fn action_pct(a: Action, pot: f32, to_call: f32, hero_bet: f32) -> Option<f32> {
    let to = match a {
        Action::Bet(x) | Action::Raise(x) | Action::AllIn(x) => x,
        _ => return None,
    };
    let add = to - hero_bet;
    Some(if to_call > 1e-6 { (add - to_call) / (pot + to_call) * 100.0 } else { add / pot * 100.0 })
}

fn path_context(s: &Solver, cfg: &SolverConfig, path: &[usize]) -> Result<PathContext, String> {
    let mut base = [0.0f32; 2];
    let mut bet = [0.0f32; 2];
    let mut acted = 0u8;
    let mut labels = Vec::new();
    let mut pcts = Vec::new();
    for k in 0..path.len() {
        let prefix = &path[..k];
        if let Some(cards) = s.chance_cards(prefix) {
            labels.push(cards[path[k]].to_string());
            pcts.push(None);
            continue;
        }
        let node = s.node_info(prefix)?;
        let p = node.player;
        let o = 1 - p;
        let a = node.actions[path[k]];
        let pot = cfg.starting_pot + base[0] + base[1] + bet[0] + bet[1];
        pcts.push(action_pct(a, pot, bet[o] - bet[p], bet[p]));
        labels.push(a.to_string());
        let mut end_street = false;
        match a {
            Action::Fold => {}
            Action::Check => {
                if acted == 0 {
                    acted = 1;
                } else {
                    end_street = true;
                }
            }
            Action::Call => {
                bet[p] = bet[o];
                end_street = true;
            }
            Action::Bet(to) | Action::Raise(to) | Action::AllIn(to) => {
                bet[p] = to;
                acted = acted.saturating_add(1);
            }
        }
        if end_street {
            base = [base[0] + bet[0], base[1] + bet[1]];
            bet = [0.0; 2];
            acted = 0;
        }
    }
    let node = s.node_info(path)?;
    let p = node.player;
    let pot = cfg.starting_pot + base[0] + base[1] + bet[0] + bet[1];
    let to_call = bet[1 - p] - bet[p];
    let action_pcts = node.actions.iter().map(|&a| action_pct(a, pot, to_call, bet[p])).collect();
    Ok(PathContext { labels, pcts, pot, to_call, action_pcts })
}

/// Turn `--line` tokens into child indices.
fn resolve_line(s: &Solver, line: &[String]) -> Result<Vec<usize>, String> {
    let mut path = Vec::new();
    for tok in line {
        if let Some(cards) = s.chance_cards(&path) {
            let c = parse_card(tok).map_err(|_| format!("'{tok}': a card is dealt here"))?;
            let i = cards.iter().position(|&x| x == c).ok_or(format!("{c} cannot be dealt here"))?;
            path.push(i);
            continue;
        }
        let node = s.node_info(&path)?;
        let i = match tok.parse::<usize>() {
            Ok(i) => i,
            Err(_) => {
                let t = tok.to_lowercase();
                node.actions
                    .iter()
                    .position(|a| a.to_string().to_lowercase().starts_with(&t))
                    .ok_or_else(|| {
                        let names: Vec<String> = node.actions.iter().map(|a| a.to_string()).collect();
                        format!("no action '{tok}' here; options: {}", names.join(", "))
                    })?
            }
        };
        path.push(i);
    }
    Ok(path)
}

fn print_node(n: &NodeInfo, per_hand: bool) {
    let who = if n.player == 0 { "OOP" } else { "IP" };
    let board: Vec<String> = n.board.iter().map(|c| c.to_string()).collect();
    println!("\n{who} to act on {}:", board.join(" "));
    for (i, (a, f)) in n.actions.iter().zip(&n.frequencies).enumerate() {
        println!("  [{i}] {:<18} {:>6.1}%", a.to_string(), f * 100.0);
    }
    if !per_hand {
        return;
    }
    let na = n.actions.len();
    let nh = n.hands.len();
    // class -> (max hand index for ordering, combos, per-action weight)
    let mut classes: BTreeMap<String, (usize, f32, Vec<f32>)> = BTreeMap::new();
    for (h, hand) in n.hands.iter().enumerate() {
        let r = n.reach[h];
        if r <= 0.0 {
            continue;
        }
        let e = classes.entry(class_name(*hand)).or_insert((0, 0.0, vec![0.0; na]));
        e.0 = e.0.max(hand.index());
        e.1 += r;
        for a in 0..na {
            e.2[a] += r * n.strategy[a * nh + h];
        }
    }
    let mut rows: Vec<_> = classes.into_iter().collect();
    rows.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    print!("\n  {:<5} {:>6}", "hand", "combos");
    for a in &n.actions {
        print!(" {:>14}", a.to_string());
    }
    println!();
    for (name, (_, combos, w)) in rows {
        print!("  {name:<5} {combos:>6.2}");
        for x in w {
            print!(" {:>13.1}%", x / combos * 100.0);
        }
        println!();
    }
}

fn write_json(n: &NodeInfo, c: &PathContext, r: &RunInfo, file: &str) -> Result<(), String> {
    let nh = n.hands.len();
    let hands: Vec<_> = n
        .hands
        .iter()
        .enumerate()
        .filter(|(h, _)| n.reach[*h] > 0.0)
        .map(|(h, hand)| {
            serde_json::json!({
                "hand": hand.to_string(),
                "reach": n.reach[h],
                "strategy": (0..n.actions.len()).map(|a| n.strategy[a * nh + h]).collect::<Vec<_>>(),
            })
        })
        .collect();
    let doc = serde_json::json!({
        "player": if n.player == 0 { "OOP" } else { "IP" },
        "board": n.board.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
        "actions": n.actions.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
        "frequencies": n.frequencies,
        "line": c.labels,
        "line_pct": c.pcts,
        "pot": c.pot,
        "to_call": c.to_call,
        "starting_pot": r.starting_pot,
        "action_pct": c.action_pcts,
        "ev": { "oop": r.ev[0], "ip": r.ev[1] },
        "exploitability_pct": r.exploitability_pct,
        "hands": hands,
    });
    std::fs::write(file, serde_json::to_string_pretty(&doc).unwrap()).map_err(|e| format!("{file}: {e}"))
}
