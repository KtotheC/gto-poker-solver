use std::fmt;

pub const RANK_CHARS: [char; 13] = ['2', '3', '4', '5', '6', '7', '8', '9', 'T', 'J', 'Q', 'K', 'A'];
pub const SUIT_CHARS: [char; 4] = ['c', 'd', 'h', 's'];

/// Number of distinct two-card starting hands (52 choose 2).
pub const NUM_HANDS: usize = 1326;

/// A card encoded as `rank * 4 + suit`, rank 0 = deuce .. 12 = ace,
/// suit 0..4 = c d h s. Fits in a `u64` bitmask via [`Card::mask`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Card(pub u8);

impl Card {
    #[inline]
    pub const fn new(rank: u8, suit: u8) -> Card {
        Card(rank * 4 + suit)
    }
    #[inline]
    pub const fn rank(self) -> u8 {
        self.0 >> 2
    }
    #[inline]
    pub const fn suit(self) -> u8 {
        self.0 & 3
    }
    #[inline]
    pub const fn mask(self) -> u64 {
        1u64 << self.0
    }
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", RANK_CHARS[self.rank() as usize], SUIT_CHARS[self.suit() as usize])
    }
}

impl fmt::Debug for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

pub fn rank_from_char(c: char) -> Option<u8> {
    let u = c.to_ascii_uppercase();
    RANK_CHARS.iter().position(|&r| r == u).map(|i| i as u8)
}

pub fn suit_from_char(c: char) -> Option<u8> {
    let l = c.to_ascii_lowercase();
    SUIT_CHARS.iter().position(|&s| s == l).map(|i| i as u8)
}

/// Parse a single card such as `"As"` or `"td"`.
pub fn parse_card(s: &str) -> Result<Card, String> {
    let mut it = s.chars();
    let (r, su) = match (it.next(), it.next(), it.next()) {
        (Some(r), Some(su), None) => (r, su),
        _ => return Err(format!("bad card '{s}'")),
    };
    let r = rank_from_char(r).ok_or_else(|| format!("bad rank in card '{s}'"))?;
    let su = suit_from_char(su).ok_or_else(|| format!("bad suit in card '{s}'"))?;
    Ok(Card::new(r, su))
}

/// Parse a list of cards, ignoring spaces/commas: `"Ks 7d 2c"`, `"Ks7d2c"`.
pub fn parse_cards(s: &str) -> Result<Vec<Card>, String> {
    let chars: Vec<char> = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if chars.len() % 2 != 0 {
        return Err(format!("odd number of characters in card list '{s}'"));
    }
    let mut out = Vec::with_capacity(chars.len() / 2);
    let mut seen = 0u64;
    for pair in chars.chunks(2) {
        let c = parse_card(&pair.iter().collect::<String>())?;
        if seen & c.mask() != 0 {
            return Err(format!("duplicate card {c} in '{s}'"));
        }
        seen |= c.mask();
        out.push(c);
    }
    Ok(out)
}

pub fn cards_mask(cards: &[Card]) -> u64 {
    cards.iter().fold(0, |m, c| m | c.mask())
}

/// A two-card hand (combo). `hi` always has the larger card index.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hand {
    pub hi: Card,
    pub lo: Card,
}

impl Hand {
    pub fn new(a: Card, b: Card) -> Hand {
        assert!(a != b, "a hand needs two different cards");
        if a.0 > b.0 {
            Hand { hi: a, lo: b }
        } else {
            Hand { hi: b, lo: a }
        }
    }

    #[inline]
    pub fn mask(self) -> u64 {
        self.hi.mask() | self.lo.mask()
    }

    /// Dense index in `0..1326`.
    #[inline]
    pub fn index(self) -> usize {
        let j = self.hi.0 as usize;
        let i = self.lo.0 as usize;
        j * (j - 1) / 2 + i
    }

    pub fn from_index(idx: usize) -> Hand {
        assert!(idx < NUM_HANDS);
        let mut j = 1usize;
        while (j + 1) * j / 2 <= idx {
            j += 1;
        }
        let i = idx - j * (j - 1) / 2;
        Hand { hi: Card(j as u8), lo: Card(i as u8) }
    }

    /// All 1326 hands in index order.
    pub fn all() -> Vec<Hand> {
        let mut v = Vec::with_capacity(NUM_HANDS);
        for j in 1..52u8 {
            for i in 0..j {
                v.push(Hand { hi: Card(j), lo: Card(i) });
            }
        }
        v
    }
}

impl fmt::Display for Hand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.hi, self.lo)
    }
}

impl fmt::Debug for Hand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The 169-class name of a hand: `"AA"`, `"AKs"`, `"T9o"`.
pub fn class_name(h: Hand) -> String {
    let (a, b) = (h.hi.rank(), h.lo.rank());
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    let (hc, lc) = (RANK_CHARS[hi as usize], RANK_CHARS[lo as usize]);
    if hi == lo {
        format!("{hc}{lc}")
    } else if h.hi.suit() == h.lo.suit() {
        format!("{hc}{lc}s")
    } else {
        format!("{hc}{lc}o")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_roundtrip() {
        for i in 0..52u8 {
            let c = Card(i);
            assert_eq!(parse_card(&c.to_string()).unwrap(), c);
        }
        assert_eq!(parse_card("As").unwrap(), Card::new(12, 3));
        assert_eq!(parse_card("2c").unwrap(), Card(0));
        assert!(parse_card("1s").is_err());
        assert!(parse_cards("AsAs").is_err());
    }

    #[test]
    fn hand_index_roundtrip() {
        let all = Hand::all();
        assert_eq!(all.len(), NUM_HANDS);
        for (i, h) in all.iter().enumerate() {
            assert_eq!(h.index(), i);
            assert_eq!(Hand::from_index(i), *h);
        }
    }

    #[test]
    fn class_names() {
        let h = |s: &str| {
            let c = parse_cards(s).unwrap();
            Hand::new(c[0], c[1])
        };
        assert_eq!(class_name(h("AsKs")), "AKs");
        assert_eq!(class_name(h("Kd As")), "AKo");
        assert_eq!(class_name(h("7c7h")), "77");
    }
}
