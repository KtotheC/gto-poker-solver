//! Hand evaluator for 5, 6 or 7 cards given as a `u64` card mask.
//!
//! The result is a [`Strength`]: higher is better, equal means a split pot.
//! Layout: `category << 20 | r1 << 16 | r2 << 12 | r3 << 8 | r4 << 4 | r5`,
//! where r1..r5 are the ranks that matter for that category, most
//! significant first. Bit-twiddling only, no lookup tables yet — a table
//! evaluator can replace this later behind the same signature.

pub type Strength = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    HighCard = 0,
    OnePair = 1,
    TwoPair = 2,
    Trips = 3,
    Straight = 4,
    Flush = 5,
    FullHouse = 6,
    Quads = 7,
    StraightFlush = 8,
}

pub fn category(s: Strength) -> Category {
    match s >> 20 {
        0 => Category::HighCard,
        1 => Category::OnePair,
        2 => Category::TwoPair,
        3 => Category::Trips,
        4 => Category::Straight,
        5 => Category::Flush,
        6 => Category::FullHouse,
        7 => Category::Quads,
        _ => Category::StraightFlush,
    }
}

#[inline]
fn make(cat: u32, ranks: &[u8]) -> Strength {
    let mut v = cat << 20;
    for (i, &r) in ranks.iter().take(5).enumerate() {
        v |= (r as u32) << (16 - 4 * i);
    }
    v
}

/// Highest straight in a 13-bit rank mask, as the rank of its top card.
#[inline]
fn straight_high(m: u16) -> Option<u8> {
    // Shift up one and put the ace in bit 0 so A-2-3-4-5 is found.
    let m = ((m as u32) << 1) | ((m as u32 >> 12) & 1);
    let s = m & (m >> 1) & (m >> 2) & (m >> 3) & (m >> 4);
    if s == 0 {
        None
    } else {
        let low = 31 - s.leading_zeros(); // lowest card of the best straight, shifted space
        Some((low + 3) as u8)
    }
}

#[inline]
fn top_ranks(m: u16, n: usize, out: &mut [u8; 5]) -> usize {
    let mut k = 0;
    let mut r = 13;
    while r > 0 && k < n {
        r -= 1;
        if m & (1 << r) != 0 {
            out[k] = r as u8;
            k += 1;
        }
    }
    k
}

/// Evaluate the best 5-card hand contained in `mask` (5–7 cards).
pub fn evaluate(mask: u64) -> Strength {
    debug_assert!((5..=7).contains(&mask.count_ones()));
    let mut suit_masks = [0u16; 4];
    let mut counts = [0u8; 13];
    let mut m = mask;
    while m != 0 {
        let c = m.trailing_zeros() as u8;
        m &= m - 1;
        suit_masks[(c & 3) as usize] |= 1 << (c >> 2);
        counts[(c >> 2) as usize] += 1;
    }

    // With at most 7 cards only one suit can hold 5+, so this is exact.
    for &sm in &suit_masks {
        if sm.count_ones() >= 5 {
            if let Some(h) = straight_high(sm) {
                return make(8, &[h]);
            }
            let mut r = [0u8; 5];
            top_ranks(sm, 5, &mut r);
            return make(5, &r);
        }
    }

    let rank_mask = suit_masks[0] | suit_masks[1] | suit_masks[2] | suit_masks[3];
    let mut quad: Option<u8> = None;
    let mut trips = [0u8; 2];
    let mut nt = 0;
    let mut pairs = [0u8; 3];
    let mut np = 0;
    for r in (0..13u8).rev() {
        match counts[r as usize] {
            4 => quad = Some(r),
            3 => {
                if nt < 2 {
                    trips[nt] = r;
                    nt += 1;
                }
            }
            2 => {
                if np < 3 {
                    pairs[np] = r;
                    np += 1;
                }
            }
            _ => {}
        }
    }

    if let Some(q) = quad {
        let mut r = [0u8; 5];
        top_ranks(rank_mask & !(1 << q), 1, &mut r);
        return make(7, &[q, r[0]]);
    }
    if nt >= 1 && (nt >= 2 || np >= 1) {
        let t = trips[0];
        let p = if nt >= 2 && (np == 0 || trips[1] > pairs[0]) { trips[1] } else { pairs[0] };
        return make(6, &[t, p]);
    }
    if let Some(h) = straight_high(rank_mask) {
        return make(4, &[h]);
    }
    if nt == 1 {
        let t = trips[0];
        let mut r = [0u8; 5];
        top_ranks(rank_mask & !(1 << t), 2, &mut r);
        return make(3, &[t, r[0], r[1]]);
    }
    if np >= 2 {
        let (a, b) = (pairs[0], pairs[1]);
        let mut r = [0u8; 5];
        top_ranks(rank_mask & !(1 << a) & !(1 << b), 1, &mut r);
        return make(2, &[a, b, r[0]]);
    }
    if np == 1 {
        let p = pairs[0];
        let mut r = [0u8; 5];
        top_ranks(rank_mask & !(1 << p), 3, &mut r);
        return make(1, &[p, r[0], r[1], r[2]]);
    }
    let mut r = [0u8; 5];
    top_ranks(rank_mask, 5, &mut r);
    make(0, &r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::{cards_mask, parse_cards};

    fn ev(s: &str) -> Strength {
        evaluate(cards_mask(&parse_cards(s).unwrap()))
    }

    #[test]
    fn categories() {
        assert_eq!(category(ev("As Ks Qs Js Ts")), Category::StraightFlush);
        assert_eq!(category(ev("5d 4d 3d 2d Ad")), Category::StraightFlush);
        assert_eq!(category(ev("9c 9d 9h 9s 2c")), Category::Quads);
        assert_eq!(category(ev("9c 9d 9h 2s 2c")), Category::FullHouse);
        assert_eq!(category(ev("Ah 9h 7h 4h 2h")), Category::Flush);
        assert_eq!(category(ev("5c 4d 3h 2s Ac")), Category::Straight);
        assert_eq!(category(ev("7c 7d 7h Ks 2c")), Category::Trips);
        assert_eq!(category(ev("7c 7d Kh Ks 2c")), Category::TwoPair);
        assert_eq!(category(ev("7c 7d Kh Qs 2c")), Category::OnePair);
        assert_eq!(category(ev("7c 9d Kh Qs 2c")), Category::HighCard);
    }

    #[test]
    fn ordering_and_kickers() {
        // wheel is the lowest straight
        assert!(ev("5c 4d 3h 2s Ac") < ev("6c 5d 4h 3s 2c"));
        assert!(ev("Ac Kd Qh Js Tc") > ev("Kc Qd Jh Ts 9c"));
        // kicker decides
        assert!(ev("Ac Ad Kh 7s 2c") > ev("Ac Ad Qh 7s 2c"));
        // 7 cards: best five only
        assert_eq!(ev("Ac Ad Kh Qs Jc 3d 2h"), ev("Ac Ad Kh Qs Jc"));
        // two trips -> full house with the lower trips as the pair
        assert_eq!(ev("9c 9d 9h 5s 5c 5d Ah"), ev("9c 9d 9h 5s 5c"));
        // three pairs -> best two + best kicker (which may be the third pair)
        assert_eq!(ev("Kc Kd 8h 8s 7c 7d 2h"), ev("Kc Kd 8h 8s 7c"));
        // straight flush beats a higher plain straight on the same board
        assert!(ev("9h 8h 7h 6h 5h Ts") > ev("Ts 9h 8h 7h 6c 5d Jc"));
        // flush vs flush compares all five
        assert!(ev("Ah Kh 9h 5h 3h") > ev("Ah Kh 9h 5h 2h"));
        // ties
        assert_eq!(ev("As Kd Qh Js 9c"), ev("Ac Kh Qd Jc 9d"));
    }

    /// Category frequencies over all 2,598,960 five-card hands.
    #[test]
    fn five_card_frequencies() {
        let mut counts = [0u64; 9];
        for a in 0..52u64 {
            for b in a + 1..52 {
                for c in b + 1..52 {
                    for d in c + 1..52 {
                        for e in d + 1..52 {
                            let m = (1 << a) | (1 << b) | (1 << c) | (1 << d) | (1 << e);
                            counts[(evaluate(m) >> 20) as usize] += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(counts, [1_302_540, 1_098_240, 123_552, 54_912, 10_200, 5_108, 3_744, 624, 40]);
    }

    /// Category frequencies over all 133,784,560 seven-card hands.
    /// Slow in debug builds: `cargo test --release -- --ignored`.
    #[test]
    #[ignore]
    fn seven_card_frequencies() {
        let mut counts = [0u64; 9];
        for a in 0..52u64 {
            for b in a + 1..52 {
                for c in b + 1..52 {
                    for d in c + 1..52 {
                        for e in d + 1..52 {
                            let m5 = (1u64 << a) | (1 << b) | (1 << c) | (1 << d) | (1 << e);
                            for f in e + 1..52 {
                                for g in f + 1..52 {
                                    counts[(evaluate(m5 | (1 << f) | (1 << g)) >> 20) as usize] += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(
            counts,
            [
                23_294_460, 58_627_800, 31_433_400, 6_461_620, 6_180_020, 4_047_644, 3_473_184,
                224_848, 41_584
            ]
        );
    }
}
