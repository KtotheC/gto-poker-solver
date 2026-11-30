use ps_core::{cards_mask, evaluate, parse_cards, Card, Hand, Range};
use ps_equity::iso::{class_hands, class_index, hand_class, NUM_CLASSES};
use ps_equity::{equity, EquityConfig, Player, PreflopTable};
use std::time::Instant;

fn hand(s: &str) -> Hand {
    let c = parse_cards(s).unwrap();
    Hand::new(c[0], c[1])
}
fn cards(s: &str) -> Vec<Card> {
    parse_cards(s).unwrap()
}
fn exact() -> EquityConfig {
    EquityConfig { force_exact: true, ..Default::default() }
}

/// Deliberately naive reference: for fixed hole hands, enumerate every
/// completion of the board with nested index loops over the remaining deck
/// and award split pots via an explicit winner list.
fn brute_fixed(holes: &[Hand], board: &[Card]) -> Vec<f64> {
    let mut used = cards_mask(board);
    for h in holes {
        used |= h.mask();
    }
    let deck: Vec<Card> = (0..52u8).map(Card).filter(|c| used & c.mask() == 0).collect();
    let need = 5 - board.len();
    let mut score = vec![0.0f64; holes.len()];
    let mut boards = 0u64;
    let mut idx = vec![0usize; need];
    // Odometer over strictly increasing index tuples.
    fn next(idx: &mut [usize], n: usize) -> bool {
        let k = idx.len();
        if k == 0 {
            return false;
        }
        let mut i = k;
        while i > 0 {
            i -= 1;
            if idx[i] < n - (k - i) {
                idx[i] += 1;
                for j in i + 1..k {
                    idx[j] = idx[j - 1] + 1;
                }
                return true;
            }
        }
        false
    }
    for (i, v) in idx.iter_mut().enumerate() {
        *v = i;
    }
    loop {
        let mut m = cards_mask(board);
        for &i in &idx {
            m |= deck[i].mask();
        }
        let s: Vec<u32> = holes.iter().map(|h| evaluate(h.mask() | m)).collect();
        let best = *s.iter().max().unwrap();
        let winners: Vec<usize> = (0..s.len()).filter(|&i| s[i] == best).collect();
        for &w in &winners {
            score[w] += 1.0 / winners.len() as f64;
        }
        boards += 1;
        if !next(&mut idx, deck.len()) {
            break;
        }
    }
    score.iter().map(|x| x / boards as f64).collect()
}

#[test]
fn aa_vs_kk_exact_matches_bruteforce_and_known_value() {
    // AhAd vs KsKc: all 1,712,304 boards, checked against a naive nested-loop enumeration
    // (to 1e-12). The value depends on suit overlap (0.8126 here, 0.8264 for AsAh vs KsKh,
    // 0.8195 for AsAh vs KsKd); the class-level average AA vs KK is the published
    // 81.95% / 18.05% (see aa_vs_kk_class_level_exact).
    let t = Instant::now();
    let r = equity(
        &[Player::Hand(hand("AhAd")), Player::Hand(hand("KsKc"))],
        &[],
        &[],
        &exact(),
    )
    .unwrap();
    eprintln!("AhAd vs KsKc exact: {:?} in {:.2?}", r.equity, t.elapsed());
    assert!(r.exact);
    assert_eq!(r.work, 1_712_304);
    let bf = brute_fixed(&[hand("AhAd"), hand("KsKc")], &[]);
    assert!((r.equity[0] - bf[0]).abs() < 1e-12, "{} vs brute {}", r.equity[0], bf[0]);
    assert!((r.equity[0] + r.equity[1] - 1.0).abs() < 1e-12);
    assert!((0.8120..0.8130).contains(&r.equity[0]), "AhAd vs KsKc = {}", r.equity[0]);
}

#[test]
fn aa_vs_kk_suit_configurations() {
    // Equity depends on suit overlap (flush interactions). Print and sanity-check a few.
    for (a, k) in [("AsAh", "KsKh"), ("AsAh", "KdKc"), ("AhAd", "KsKc"), ("AsAh", "KsKd")] {
        let r = equity(&[Player::Hand(hand(a)), Player::Hand(hand(k))], &[], &[], &exact()).unwrap();
        eprintln!("{a} vs {k}: {:.6}", r.equity[0]);
        assert!((0.80..0.83).contains(&r.equity[0]));
    }
}

#[test]
fn aks_vs_qq_specific_hands() {
    // AsKs vs QhQd (flush draws possible for AKs): ~46% vs ~54%.
    let r = equity(&[Player::Hand(hand("AsKs")), Player::Hand(hand("QhQd"))], &[], &[], &exact()).unwrap();
    eprintln!("AsKs vs QhQd: {:?}", r.equity);
    assert!((0.455..0.475).contains(&r.equity[0]), "{}", r.equity[0]);
    let bf = brute_fixed(&[hand("AsKs"), hand("QhQd")], &[]);
    assert!((r.equity[0] - bf[0]).abs() < 1e-12);
}

#[test]
fn aks_vs_qq_ranges_monte_carlo() {
    let p = [Player::Range(Range::parse("AKs").unwrap()), Player::Range(Range::parse("QQ").unwrap())];
    let cfg = EquityConfig { exact_threshold: 0, samples: 600_000, ..Default::default() };
    let r = equity(&p, &[], &[], &cfg).unwrap();
    eprintln!("AKs vs QQ MC: {:?} se {:?}", r.equity, r.std_err);
    assert!(!r.exact);
    assert!((r.equity[0] - 0.46).abs() < 0.01 + 4.0 * r.std_err[0], "{}", r.equity[0]);
    assert!((r.equity[0] + r.equity[1] - 1.0).abs() < 1e-9);
}

#[test]
fn three_way_aa_kk_qq_matches_bruteforce_on_flop() {
    // Small scale: on a flop the exact result must equal the naive reference.
    let hs = [hand("AhAd"), hand("KsKc"), hand("QhQs")];
    let board = cards("7c4d2s");
    let p: Vec<Player> = hs.iter().map(|&h| Player::Hand(h)).collect();
    let r = equity(&p, &board, &[], &exact()).unwrap();
    let bf = brute_fixed(&hs, &board);
    for i in 0..3 {
        assert!((r.equity[i] - bf[i]).abs() < 1e-12, "player {i}: {} vs {}", r.equity[i], bf[i]);
    }
    assert!((r.equity.iter().sum::<f64>() - 1.0).abs() < 1e-12);
}

#[test]
fn three_way_aa_kk_qq_preflop_roughly_66_18_16() {
    let hs = [hand("AhAd"), hand("KsKc"), hand("QhQs")];
    let p: Vec<Player> = hs.iter().map(|&h| Player::Hand(h)).collect();
    let r = equity(&p, &[], &[], &exact()).unwrap();
    eprintln!("AA/KK/QQ exact: {:?}", r.equity);
    // Reference brute force (slow path, one full pass of C(46,5) = 1,370,754 boards).
    let bf = brute_fixed(&hs, &[]);
    for i in 0..3 {
        assert!((r.equity[i] - bf[i]).abs() < 1e-12);
    }
    assert!((r.equity[0] - 0.66).abs() < 0.03, "{:?}", r.equity);
    assert!((r.equity[1] - 0.18).abs() < 0.03, "{:?}", r.equity);
    assert!((r.equity[2] - 0.16).abs() < 0.03, "{:?}", r.equity);
}

#[test]
fn range_exact_matches_naive_assignment_loop_with_blockers() {
    // Turn board, ranges with card removal between players and three-way.
    let board = cards("Jh9d4c2s");
    let ranges = ["AA,KQs:0.5", "KK,AKs", "TT,JJ"];
    let ps: Vec<Player> = ranges.iter().map(|s| Player::Range(Range::parse(s).unwrap())).collect();
    let r = equity(&ps, &board, &cards("3h"), &exact()).unwrap();

    // Naive: loop all hand triples, weight by product, brute-force each.
    let rs: Vec<Range> = ranges.iter().map(|s| Range::parse(s).unwrap()).collect();
    let all = Hand::all();
    let blocked = cards_mask(&board) | cards("3h")[0].mask();
    let mut num = [0.0f64; 3];
    let mut den = 0.0f64;
    for a in &all {
        for b in &all {
            for c in &all {
                let (wa, wb, wc) = (rs[0].weights[a.index()], rs[1].weights[b.index()], rs[2].weights[c.index()]);
                if wa == 0.0 || wb == 0.0 || wc == 0.0 {
                    continue;
                }
                let (ma, mb, mc) = (a.mask(), b.mask(), c.mask());
                if (ma & mb) | (ma & mc) | (mb & mc) | (blocked & (ma | mb | mc)) != 0 {
                    continue;
                }
                // 44-6=... remaining river cards; brute_fixed knows nothing of the dead 3h, so
                // enumerate the river here directly.
                let w = wa as f64 * wb as f64 * wc as f64;
                let used = blocked | ma | mb | mc;
                let mut n_boards = 0.0;
                let mut s = [0.0f64; 3];
                for card in 0..52u8 {
                    if used & (1u64 << card) != 0 {
                        continue;
                    }
                    let m = cards_mask(&board) | (1u64 << card);
                    let st = [evaluate(ma | m), evaluate(mb | m), evaluate(mc | m)];
                    let best = *st.iter().max().unwrap();
                    let k = st.iter().filter(|&&x| x == best).count() as f64;
                    for i in 0..3 {
                        if st[i] == best {
                            s[i] += 1.0 / k;
                        }
                    }
                    n_boards += 1.0;
                }
                for i in 0..3 {
                    num[i] += w * s[i];
                }
                den += w * n_boards;
            }
        }
    }
    for i in 0..3 {
        assert!((r.equity[i] - num[i] / den).abs() < 1e-9, "player {i}: {} vs {}", r.equity[i], num[i] / den);
    }
    assert!((r.equity.iter().sum::<f64>() - 1.0).abs() < 1e-9);
}

#[test]
fn split_pots_are_shared() {
    // Board is a royal flush: everyone chops.
    let board = cards("AsKsQsJsTs");
    let ps = [
        Player::Hand(hand("2c3c")),
        Player::Hand(hand("4d5d")),
        Player::Hand(hand("6h7h")),
    ];
    let r = equity(&ps, &board, &[], &EquityConfig::default()).unwrap();
    for e in &r.equity {
        assert!((e - 1.0 / 3.0).abs() < 1e-12);
    }
    // Two of three tie for best on the river.
    let board = cards("9c9d9h9s2d");
    let ps = [
        Player::Hand(hand("Ac3c")), // ace kicker
        Player::Hand(hand("Kd5c")), // king kicker: loses
        Player::Hand(hand("Ah4d")), // ace kicker: ties with player 1
    ];
    let r = equity(&ps, &board, &[], &EquityConfig::default()).unwrap();
    assert!((r.equity[0] - 0.5).abs() < 1e-12 && (r.equity[2] - 0.5).abs() < 1e-12 && r.equity[1] == 0.0);
}

#[test]
fn mc_agrees_with_exact_on_flop_spot() {
    let ps = [
        Player::Range(Range::parse("QQ+,AK").unwrap()),
        Player::Range(Range::parse("TT-88,AQs,KJs").unwrap()),
        Player::Hand(hand("Jh9h")),
    ];
    let board = cards("Ks7d2c");
    let ex = equity(&ps, &board, &[], &exact()).unwrap();
    assert!(ex.exact);
    let cfg = EquityConfig { exact_threshold: 0, samples: 400_000, seed: 7, ..Default::default() };
    let mc = equity(&ps, &board, &[], &cfg).unwrap();
    assert!(!mc.exact);
    for i in 0..3 {
        let d = (mc.equity[i] - ex.equity[i]).abs();
        assert!(d < 3.0 * mc.std_err[i], "player {i}: mc {} exact {} se {}", mc.equity[i], ex.equity[i], mc.std_err[i]);
        assert!(mc.std_err[i] > 0.0 && mc.std_err[i] < 0.002);
    }
    assert!((mc.equity.iter().sum::<f64>() - 1.0).abs() < 1e-9);
    assert!((ex.equity.iter().sum::<f64>() - 1.0).abs() < 1e-9);
    // Deterministic for a fixed seed regardless of thread scheduling.
    let mc2 = equity(&ps, &board, &[], &cfg).unwrap();
    assert_eq!(mc.equity, mc2.equity);
}

#[test]
fn input_validation() {
    let p = |s: &str| Player::Hand(hand(s));
    assert!(equity(&[p("AsKs")], &[], &[], &exact()).is_err());
    assert!(equity(&[p("AsKs"), p("QdQs")], &cards("As7d2c"), &[], &exact()).is_err());
    assert!(equity(&[p("AsKs"), p("QdQs")], &[], &cards("Ad"), &exact()).is_ok());
    let aa = Player::Range(Range::parse("AA").unwrap());
    // Two players, one holding AhAd..., range AA vs AsAh-style specific conflicts resolve by removal.
    let r = equity(&[aa.clone(), p("AsAh")], &[], &[], &exact()).unwrap();
    assert!((r.equity[0] + r.equity[1] - 1.0).abs() < 1e-12);
    // Four aces can't be split across three AA ranges with dead aces.
    assert!(equity(&[aa.clone(), aa.clone(), aa], &[], &[], &exact()).is_err());
}

#[test]
#[ignore = "slow: full class-vs-class exact enumeration (~tens of seconds)"]
fn aa_vs_kk_class_level_exact() {
    let ps = [Player::Range(Range::parse("AA").unwrap()), Player::Range(Range::parse("KK").unwrap())];
    let t = Instant::now();
    let r = equity(&ps, &[], &[], &exact()).unwrap();
    eprintln!("AA vs KK ranges exact: {:?} in {:.2?}", r.equity, t.elapsed());
    // Published pokerstove-style value for AA vs KK: 81.95%.
    assert!((r.equity[0] - 0.8195).abs() < 0.0005, "{}", r.equity[0]);
}

#[test]
fn preflop_table_small_build_and_roundtrip() {
    let t = Instant::now();
    let tab = PreflopTable::build(300, 1);
    eprintln!("169x169 table, 300 samples/pair: {:.2?}", t.elapsed());
    for a in 0..NUM_CLASSES {
        assert_eq!(tab.get(a, a), 0.5);
        for b in 0..NUM_CLASSES {
            assert!((tab.get(a, b) + tab.get(b, a) - 1.0).abs() < 1e-6);
        }
    }
    let aa = class_index("AA").unwrap();
    let kk = class_index("KK").unwrap();
    let sevtwo = class_index("72o").unwrap();
    assert!((tab.get(aa, kk) - 0.82).abs() < 0.05);
    assert!(tab.get(aa, sevtwo) > 0.8);
    let path = std::env::temp_dir().join("ps_equity_test_table.bin");
    tab.save(&path).unwrap();
    let back = PreflopTable::load(&path).unwrap();
    assert_eq!(back.equity, tab.equity);
    assert_eq!(back.samples_per_pair, 300);
    std::fs::remove_file(path).ok();
    // sanity: class machinery agrees with hand_class
    for h in class_hands(aa) {
        assert_eq!(hand_class(h), aa);
    }
}

#[test]
#[ignore = "slow: high-sample 169x169 build"]
fn preflop_table_high_sample() {
    let t = Instant::now();
    let tab = PreflopTable::build(20_000, 42);
    eprintln!("169x169 table, 20000 samples/pair: {:.2?}", t.elapsed());
    let aa = class_index("AA").unwrap();
    let kk = class_index("KK").unwrap();
    let aks = class_index("AKs").unwrap();
    let qq = class_index("QQ").unwrap();
    eprintln!("AA v KK {:.4}, AKs v QQ {:.4}", tab.get(aa, kk), tab.get(aks, qq));
    assert!((tab.get(aa, kk) - 0.819).abs() < 0.01);
    assert!((tab.get(aks, qq) - 0.46).abs() < 0.01);
}
