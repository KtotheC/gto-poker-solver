//! Checks the solver against results that are known in closed form.

use ps_core::{cards_mask, evaluate, parse_cards, Hand, Range};
use ps_solver::{Action, Solver, SolverConfig};

fn solve(cfg: &SolverConfig, iters: u32) -> Solver {
    let mut s = Solver::new(cfg).unwrap();
    for _ in 0..iters {
        s.iterate();
    }
    s
}

fn action_index(info: &ps_solver::NodeInfo, pred: impl Fn(&Action) -> bool) -> usize {
    info.actions.iter().position(pred).expect("action not found")
}

/// Classic polarised river: IP holds nuts or air, OOP holds only bluff
/// catchers and can only check, IP may bet pot. Equilibrium: IP bets all
/// value and bluffs so bluffs are 1/3 of the betting range; OOP calls 50%.
#[test]
fn polarised_river_pot_bet() {
    let cfg = SolverConfig::from_toml(
        r#"
        board = "Kh Qd 7c 4s 2h"
        oop_range = "JJ"          # 6 bluff catchers
        ip_range = "KK,65s"       # 3 nut combos (sets), 4 air combos
        starting_pot = 100
        effective_stack = 100
        [river.ip]
        bet = [100]
        "#,
    )
    .unwrap();
    let s = solve(&cfg, 2000);
    let expl = s.exploitability_pct();
    assert!(expl < 0.2, "exploitability {expl}% pot");

    // root: OOP can only check
    let root = s.node_info(&[]).unwrap();
    assert_eq!(root.actions, vec![Action::Check]);

    // IP after the check
    let ip = s.node_info(&[0]).unwrap();
    let bet = action_index(&ip, |a| matches!(a, Action::AllIn(_) | Action::Bet(_)));
    let n = ip.hands.len();
    let (mut value_bet, mut value_n, mut air_bet, mut air_n) = (0.0, 0.0, 0.0, 0.0);
    for (h, hand) in ip.hands.iter().enumerate() {
        let f = ip.strategy[bet * n + h];
        if hand.hi.rank() == hand.lo.rank() {
            value_bet += f;
            value_n += 1.0;
        } else {
            air_bet += f;
            air_n += 1.0;
        }
    }
    let (vb, ab) = (value_bet / value_n, air_bet / air_n);
    assert!(vb > 0.97, "value bet freq {vb}");
    assert!((ab - 0.375).abs() < 0.04, "bluff freq {ab}, expected 0.375");

    // OOP facing the bet
    let oop = s.node_info(&[0, bet]).unwrap();
    let call = action_index(&oop, |a| *a == Action::Call);
    let cf = oop.frequencies[call];
    assert!((cf - 0.5).abs() < 0.04, "call freq {cf}, expected 0.5");
}

/// With no betting allowed, each player's EV must equal pot * equity, which
/// we compute by brute force. Exercises chance nodes and card removal.
#[test]
fn check_down_turn_matches_brute_force_equity() {
    let board = "Ah 9d 4c 2s";
    let oop = "AA,KQs,T9s,99:0.5";
    let ip = "KK,AQo,QJs,99,A9s";
    let cfg = SolverConfig::from_toml(&format!(
        r#"
        board = "{board}"
        oop_range = "{oop}"
        ip_range = "{ip}"
        starting_pot = 10
        effective_stack = 50
        "#
    ))
    .unwrap();
    let s = solve(&cfg, 1);

    let b = cards_mask(&parse_cards(board).unwrap());
    let (r0, r1) = (Range::parse(oop).unwrap(), Range::parse(ip).unwrap());
    let all = Hand::all();
    let (mut num, mut den) = (0f64, 0f64);
    for h in &all {
        let w0 = r0.weights[h.index()] as f64;
        if w0 == 0.0 || h.mask() & b != 0 {
            continue;
        }
        for o in &all {
            let w1 = r1.weights[o.index()] as f64;
            if w1 == 0.0 || o.mask() & (b | h.mask()) != 0 {
                continue;
            }
            let mut share = 0f64;
            let mut cnt = 0f64;
            for c in 0..52u64 {
                let m = 1u64 << c;
                if m & (b | h.mask() | o.mask()) != 0 {
                    continue;
                }
                let (x, y) = (evaluate(b | m | h.mask()), evaluate(b | m | o.mask()));
                share += if x > y { 1.0 } else if x == y { 0.5 } else { 0.0 };
                cnt += 1.0;
            }
            num += w0 * w1 * share / cnt;
            den += w0 * w1;
        }
    }
    let equity = num / den;
    let ev = s.expected_values();
    assert!((ev[0] as f64 - 10.0 * equity).abs() < 1e-3, "OOP EV {} vs {}", ev[0], 10.0 * equity);
    assert!((ev[0] + ev[1] - 10.0).abs() < 1e-3, "EVs must sum to the pot: {ev:?}");
    assert!(s.exploitability().abs() < 1e-3);
}

/// A small turn solve with real betting converges.
#[test]
fn turn_solve_converges() {
    let cfg = SolverConfig::from_toml(
        r#"
        board = "Qs Jh 2h 8d"
        oop_range = "AQ,KQ,QJ,JT,T9,98s,A2s-A5s,22,88,JJ,QQ"
        ip_range = "AK,AQ,KJ,QT,99-TT,AhKh,Ah5h,KhTh,7h6h"
        starting_pot = 20
        effective_stack = 40
        max_raises = 1
        [turn.oop]
        bet = [50]
        raise = [100]
        [turn.ip]
        bet = [50]
        raise = [100]
        [river.oop]
        bet = [75]
        allin = true
        [river.ip]
        bet = [75]
        allin = true
        "#,
    )
    .unwrap();
    let mut s = Solver::new(&cfg).unwrap();
    s.iterate();
    let early = s.exploitability_pct();
    for _ in 0..299 {
        s.iterate();
    }
    let late = s.exploitability_pct();
    assert!(late < early, "exploitability did not fall: {early} -> {late}");
    assert!(late < 1.0, "turn solve exploitability {late}% after 300 iterations");
    let ev = s.expected_values();
    assert!((ev[0] + ev[1] - 20.0).abs() < 1e-2);
}
