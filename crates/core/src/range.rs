//! Range parsing in the usual solver notation.
//!
//! Supported tokens, comma separated, each with an optional `:weight`
//! (0.0–1.0, default 1.0). Later tokens overwrite earlier ones.
//!
//! - `AA`, `AKs`, `AKo`, `AK` (suited + offsuit)
//! - `22+`, `ATs+`, `KTo+`, `A9+`
//! - `22-55`, `A2s-A5s`, `K9o-KQo`
//! - specific combos: `AsKs`, `7h7d`

use crate::card::{parse_card, rank_from_char, Card, Hand, NUM_HANDS};

#[derive(Clone, Debug)]
pub struct Range {
    /// Weight per hand, indexed by [`Hand::index`].
    pub weights: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Pair,
    Suited,
    Offsuit,
    Any,
}

#[derive(Clone, Copy, Debug)]
struct Class {
    hi: u8,
    lo: u8,
    kind: Kind,
}

impl Default for Range {
    fn default() -> Self {
        Range::empty()
    }
}

impl Range {
    pub fn empty() -> Range {
        Range { weights: vec![0.0; NUM_HANDS] }
    }

    pub fn full() -> Range {
        Range { weights: vec![1.0; NUM_HANDS] }
    }

    pub fn parse(s: &str) -> Result<Range, String> {
        let mut r = Range::empty();
        for raw in s.split(',') {
            let tok: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
            if tok.is_empty() {
                continue;
            }
            let (body, weight) = match tok.split_once(':') {
                Some((b, w)) => {
                    let w: f32 = w.parse().map_err(|_| format!("bad weight in '{tok}'"))?;
                    if !(0.0..=1.0).contains(&w) {
                        return Err(format!("weight out of range in '{tok}'"));
                    }
                    (b.to_string(), w)
                }
                None => (tok.clone(), 1.0),
            };
            for idx in parse_token(&body)? {
                r.weights[idx] = weight;
            }
        }
        Ok(r)
    }

    /// Total weighted combos (ignoring board blockers).
    pub fn num_combos(&self) -> f32 {
        self.weights.iter().sum()
    }
}

fn parse_class(s: &str) -> Result<Class, String> {
    let ch: Vec<char> = s.chars().collect();
    if ch.len() < 2 || ch.len() > 3 {
        return Err(format!("bad hand class '{s}'"));
    }
    let a = rank_from_char(ch[0]).ok_or_else(|| format!("bad rank in '{s}'"))?;
    let b = rank_from_char(ch[1]).ok_or_else(|| format!("bad rank in '{s}'"))?;
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    let kind = match (hi == lo, ch.get(2).map(|c| c.to_ascii_lowercase())) {
        (true, None) => Kind::Pair,
        (true, Some(_)) => return Err(format!("pairs cannot be suited/offsuit: '{s}'")),
        (false, None) => Kind::Any,
        (false, Some('s')) => Kind::Suited,
        (false, Some('o')) => Kind::Offsuit,
        _ => return Err(format!("bad suffix in '{s}'")),
    };
    Ok(Class { hi, lo, kind })
}

fn class_combos(c: Class, out: &mut Vec<usize>) {
    let mut push = |a: Card, b: Card| out.push(Hand::new(a, b).index());
    match c.kind {
        Kind::Pair => {
            for s1 in 0..4 {
                for s2 in s1 + 1..4 {
                    push(Card::new(c.hi, s1), Card::new(c.hi, s2));
                }
            }
        }
        Kind::Suited | Kind::Offsuit | Kind::Any => {
            for s1 in 0..4 {
                for s2 in 0..4 {
                    let suited = s1 == s2;
                    let take = match c.kind {
                        Kind::Suited => suited,
                        Kind::Offsuit => !suited,
                        _ => true,
                    };
                    if take {
                        push(Card::new(c.hi, s1), Card::new(c.lo, s2));
                    }
                }
            }
        }
    }
}

fn parse_token(tok: &str) -> Result<Vec<usize>, String> {
    let mut out = Vec::new();
    if !tok.is_ascii() {
        return Err(format!("unexpected characters in '{tok}'"));
    }

    // Specific combo, e.g. "AsKs".
    if tok.len() == 4 && !tok.contains('-') && !tok.contains('+') {
        let a = parse_card(&tok[0..2])?;
        let b = parse_card(&tok[2..4])?;
        if a == b {
            return Err(format!("duplicate card in '{tok}'"));
        }
        out.push(Hand::new(a, b).index());
        return Ok(out);
    }

    if let Some((x, y)) = tok.split_once('-') {
        let a = parse_class(x)?;
        let b = parse_class(y)?;
        if a.kind != b.kind {
            return Err(format!("mismatched range ends in '{tok}'"));
        }
        if a.kind == Kind::Pair {
            for r in a.hi.min(b.hi)..=a.hi.max(b.hi) {
                class_combos(Class { hi: r, lo: r, kind: Kind::Pair }, &mut out);
            }
        } else {
            if a.hi != b.hi {
                return Err(format!("range ends must share the top card: '{tok}'"));
            }
            for lo in a.lo.min(b.lo)..=a.lo.max(b.lo) {
                class_combos(Class { hi: a.hi, lo, kind: a.kind }, &mut out);
            }
        }
        return Ok(out);
    }

    if let Some(base) = tok.strip_suffix('+') {
        let c = parse_class(base)?;
        if c.kind == Kind::Pair {
            for r in c.hi..13 {
                class_combos(Class { hi: r, lo: r, kind: Kind::Pair }, &mut out);
            }
        } else {
            for lo in c.lo..c.hi {
                class_combos(Class { hi: c.hi, lo, kind: c.kind }, &mut out);
            }
        }
        return Ok(out);
    }

    class_combos(parse_class(tok)?, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> f32 {
        Range::parse(s).unwrap().num_combos()
    }

    #[test]
    fn combo_counts() {
        assert_eq!(n("AA"), 6.0);
        assert_eq!(n("AKs"), 4.0);
        assert_eq!(n("AKo"), 12.0);
        assert_eq!(n("AK"), 16.0);
        assert_eq!(n("KA"), 16.0);
        assert_eq!(n("22+"), 78.0);
        assert_eq!(n("ATs+"), 16.0);
        assert_eq!(n("A2s-A5s"), 16.0);
        assert_eq!(n("55-22"), 24.0);
        assert_eq!(n("AsKs"), 1.0);
        assert_eq!(n("AA:0.5"), 3.0);
        assert_eq!(n("AA,AA:0.5"), 3.0);
        assert_eq!(n("AA, KK , AKs"), 16.0);
        assert_eq!(n(""), 0.0);
    }

    #[test]
    fn errors() {
        assert!(Range::parse("AAs").is_err());
        assert!(Range::parse("AXs").is_err());
        assert!(Range::parse("A2s-K5s").is_err());
        assert!(Range::parse("AA:2").is_err());
    }
}
