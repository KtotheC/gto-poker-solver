//! Isomorphism utilities: the 169 preflop hand classes and suit-canonical flops.

use std::sync::OnceLock;

use ps_core::card::RANK_CHARS;
use ps_core::{Card, Hand};

// ------------------------------------------------------------- suit perms

/// A permutation of the four suits: `map[old_suit] = new_suit`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct SuitPerm(pub [u8; 4]);

impl SuitPerm {
    pub const IDENTITY: SuitPerm = SuitPerm([0, 1, 2, 3]);

    /// All 24 permutations (identity first).
    pub fn all() -> &'static [SuitPerm; 24] {
        static ALL: OnceLock<[SuitPerm; 24]> = OnceLock::new();
        ALL.get_or_init(|| {
            let mut out = [SuitPerm::IDENTITY; 24];
            let mut n = 0;
            for a in 0..4u8 {
                for b in 0..4u8 {
                    for c in 0..4u8 {
                        for d in 0..4u8 {
                            if a != b && a != c && a != d && b != c && b != d && c != d {
                                out[n] = SuitPerm([a, b, c, d]);
                                n += 1;
                            }
                        }
                    }
                }
            }
            out
        })
    }

    #[inline]
    pub fn card(self, c: Card) -> Card {
        Card::new(c.rank(), self.0[c.suit() as usize])
    }

    #[inline]
    pub fn hand(self, h: Hand) -> Hand {
        Hand::new(self.card(h.hi), self.card(h.lo))
    }

    pub fn mask(self, m: u64) -> u64 {
        let mut out = 0u64;
        let mut x = m;
        while x != 0 {
            let i = x.trailing_zeros() as u8;
            x &= x - 1;
            out |= self.card(Card(i)).mask();
        }
        out
    }

    /// The inverse permutation (`inv.card(self.card(c)) == c`).
    pub fn inverse(self) -> SuitPerm {
        let mut inv = [0u8; 4];
        for (old, &new) in self.0.iter().enumerate() {
            inv[new as usize] = old as u8;
        }
        SuitPerm(inv)
    }
}

// ----------------------------------------------------------- 169 classes

pub const NUM_CLASSES: usize = 169;

/// Class index of a hand in the standard 13x13 grid layout: with ranks
/// `hi >= lo`, pairs and suited hands are `hi * 13 + lo`, offsuit hands are
/// `lo * 13 + hi`. So `AA = 168`, `AKs = 167`, `AKo = 155`, `32s = 14`.
pub fn hand_class(h: Hand) -> usize {
    let (a, b) = (h.hi.rank() as usize, h.lo.rank() as usize);
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    if hi == lo || h.hi.suit() == h.lo.suit() {
        hi * 13 + lo
    } else {
        lo * 13 + hi
    }
}

/// `(hi_rank, lo_rank, suited)` for a class index; pairs have `hi == lo`, `suited == false`.
fn class_parts(idx: usize) -> (u8, u8, bool) {
    assert!(idx < NUM_CLASSES);
    let (r, c) = ((idx / 13) as u8, (idx % 13) as u8);
    if r >= c {
        (r, c, r != c)
    } else {
        (c, r, false)
    }
}

/// Class name, e.g. `"AA"`, `"AKs"`, `"T9o"`.
pub fn class_name_of(idx: usize) -> String {
    let (hi, lo, suited) = class_parts(idx);
    let (h, l) = (RANK_CHARS[hi as usize], RANK_CHARS[lo as usize]);
    if hi == lo {
        format!("{h}{l}")
    } else {
        format!("{h}{l}{}", if suited { 's' } else { 'o' })
    }
}

/// Parse a class name (`"AA"`, `"AKs"`, `"72o"`) into its index.
pub fn class_index(name: &str) -> Option<usize> {
    let ch: Vec<char> = name.chars().collect();
    if ch.len() < 2 || ch.len() > 3 {
        return None;
    }
    let a = ps_core::card::rank_from_char(ch[0])? as usize;
    let b = ps_core::card::rank_from_char(ch[1])? as usize;
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    match (hi == lo, ch.get(2).map(|c| c.to_ascii_lowercase())) {
        (true, None) => Some(hi * 13 + lo),
        (false, Some('s')) => Some(hi * 13 + lo),
        (false, Some('o')) => Some(lo * 13 + hi),
        _ => None,
    }
}

/// Number of combos in a class: 6 (pair), 4 (suited) or 12 (offsuit).
pub fn class_size(idx: usize) -> usize {
    let (hi, lo, suited) = class_parts(idx);
    if hi == lo {
        6
    } else if suited {
        4
    } else {
        12
    }
}

/// All combos of a class, in ascending hand-index order.
pub fn class_hands(idx: usize) -> Vec<Hand> {
    let (hi, lo, suited) = class_parts(idx);
    let mut out = Vec::with_capacity(class_size(idx));
    for s1 in 0..4u8 {
        for s2 in 0..4u8 {
            let take = if hi == lo { s1 < s2 } else if suited { s1 == s2 } else { s1 != s2 };
            if take {
                out.push(Hand::new(Card::new(hi, s1), Card::new(lo, s2)));
            }
        }
    }
    out.sort_by_key(|h| h.index());
    out
}

// -------------------------------------------------------- canonical flops

/// A suit-canonical flop with the number of raw flops it represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanonicalFlop {
    /// Cards in ascending card-index order.
    pub cards: [Card; 3],
    /// Number of the 22100 flops that map to this one under suit permutation.
    pub multiplicity: u32,
}

pub const NUM_FLOPS: usize = 22100;
pub const NUM_CANONICAL_FLOPS: usize = 1755;

fn sorted3(mut c: [Card; 3]) -> [Card; 3] {
    c.sort();
    c
}

/// Canonical form of `flop` and the permutation that produced it
/// (`perm.card(original)` gives the canonical cards, as a set). The canonical
/// form is the lexicographically smallest sorted card triple over all 24 suit
/// permutations.
pub fn canonicalize_flop(flop: [Card; 3]) -> ([Card; 3], SuitPerm) {
    let mut best = sorted3(flop);
    let mut best_perm = SuitPerm::IDENTITY;
    for &p in SuitPerm::all().iter() {
        let c = sorted3([p.card(flop[0]), p.card(flop[1]), p.card(flop[2])]);
        if c < best {
            best = c;
            best_perm = p;
        }
    }
    (best, best_perm)
}

/// The 1755 canonical flops, sorted, with multiplicities (summing to 22100).
pub fn canonical_flops() -> &'static [CanonicalFlop] {
    static FLOPS: OnceLock<Vec<CanonicalFlop>> = OnceLock::new();
    FLOPS.get_or_init(|| {
        let mut map: std::collections::BTreeMap<[Card; 3], u32> = std::collections::BTreeMap::new();
        for a in 0..52u8 {
            for b in a + 1..52 {
                for c in b + 1..52 {
                    let (canon, _) = canonicalize_flop([Card(a), Card(b), Card(c)]);
                    *map.entry(canon).or_insert(0) += 1;
                }
            }
        }
        map.into_iter().map(|(cards, multiplicity)| CanonicalFlop { cards, multiplicity }).collect()
    })
}

/// Index into [`canonical_flops`] of the canonical form of `flop`, plus the permutation used.
pub fn canonical_flop_index(flop: [Card; 3]) -> (usize, SuitPerm) {
    let (canon, perm) = canonicalize_flop(flop);
    let idx = canonical_flops().binary_search_by(|f| f.cards.cmp(&canon)).expect("canonical flop is in the table");
    (idx, perm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ps_core::{class_name, parse_cards};

    #[test]
    fn classes_partition_all_combos() {
        let mut seen = vec![0u32; 1326];
        let mut total = 0;
        for idx in 0..NUM_CLASSES {
            let hands = class_hands(idx);
            assert_eq!(hands.len(), class_size(idx));
            let name = class_name_of(idx);
            assert_eq!(class_index(&name), Some(idx), "{name}");
            for h in hands {
                assert_eq!(hand_class(h), idx);
                assert_eq!(class_name(h), name);
                seen[h.index()] += 1;
                total += 1;
            }
        }
        assert_eq!(total, 1326);
        assert!(seen.iter().all(|&n| n == 1), "every combo is in exactly one class");
        assert_eq!(class_name_of(168), "AA");
        assert_eq!(class_name_of(167), "AKs");
        assert_eq!(class_name_of(155), "AKo");
        assert_eq!(class_index("72o").map(class_name_of).as_deref(), Some("72o"));
    }

    #[test]
    fn suit_perm_basics() {
        assert_eq!(SuitPerm::all().len(), 24);
        let mut set = std::collections::HashSet::new();
        for &p in SuitPerm::all() {
            set.insert(p);
            let inv = p.inverse();
            for i in 0..52 {
                assert_eq!(inv.card(p.card(Card(i))), Card(i));
            }
        }
        assert_eq!(set.len(), 24);
        let p = SuitPerm([3, 2, 1, 0]);
        let c = parse_cards("AsKh").unwrap();
        let h = Hand::new(c[0], c[1]);
        assert_eq!(p.hand(h).mask(), p.mask(h.mask()));
        assert_eq!(p.card(c[0]).to_string(), "Ac");
        assert_eq!(p.card(c[1]).to_string(), "Kd");
    }

    #[test]
    fn flops_1755_and_22100() {
        let fl = canonical_flops();
        assert_eq!(fl.len(), NUM_CANONICAL_FLOPS);
        assert_eq!(fl.iter().map(|f| f.multiplicity as usize).sum::<usize>(), NUM_FLOPS);
        // Known multiplicities: rainbow = 24, monotone = 4, two-tone = 12 (distinct ranks).
        let m = |s: &str| {
            let c = parse_cards(s).unwrap();
            let (i, _) = canonical_flop_index([c[0], c[1], c[2]]);
            fl[i].multiplicity
        };
        assert_eq!(m("AsKd2c"), 24);
        assert_eq!(m("AsKs2s"), 4);
        assert_eq!(m("AsKs2d"), 12);
        assert_eq!(m("AsAd2c"), 12);
        assert_eq!(m("AsAhAd"), 4);
    }

    #[test]
    fn canonicalization_is_consistent() {
        // Every raw flop maps to a canonical flop that is the image under the returned perm,
        // and all suit permutations of a flop share the same canonical form.
        for a in (0..52u8).step_by(3) {
            for b in (a + 1..52).step_by(2) {
                for c in b + 1..52 {
                    let f = [Card(a), Card(b), Card(c)];
                    let (canon, perm) = canonicalize_flop(f);
                    assert_eq!(canon, sorted3([perm.card(f[0]), perm.card(f[1]), perm.card(f[2])]));
                    for &q in SuitPerm::all().iter().step_by(5) {
                        let g = [q.card(f[0]), q.card(f[1]), q.card(f[2])];
                        assert_eq!(canonicalize_flop(g).0, canon);
                    }
                }
            }
        }
    }
}
