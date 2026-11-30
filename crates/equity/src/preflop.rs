//! 169x169 heads-up all-in preflop equity matrix (class vs class).
//!
//! Entry `(a, b)` is the equity of class `a` against class `b`, averaged over
//! all non-conflicting combo pairs (every combo pair equally likely). Suit
//! symmetry makes the class-vs-class average identical to fixing one
//! representative combo, but we simply sample combo pairs uniformly.
//!
//! The full exact table needs ~10^11 evaluations, so it is built by Monte
//! Carlo (`samples_per_pair` random combo pairs + boards per matchup),
//! seeded and deterministic. `table[b][a] = 1 - table[a][b]`.

use std::io::{Read, Write};
use std::path::Path;

use ps_core::eval::evaluate;
use rayon::prelude::*;

use crate::iso::{class_hands, NUM_CLASSES};
use crate::rng::Rng;

const MAGIC: &[u8; 4] = b"PSEQ";
const VERSION: u32 = 1;

#[derive(Clone, Debug)]
pub struct PreflopTable {
    /// Row-major `NUM_CLASSES x NUM_CLASSES`: equity of row class vs column class.
    pub equity: Vec<f32>,
    /// Monte Carlo samples per class pair used to build it.
    pub samples_per_pair: u32,
    pub seed: u64,
}

impl PreflopTable {
    #[inline]
    pub fn get(&self, a: usize, b: usize) -> f32 {
        self.equity[a * NUM_CLASSES + b]
    }

    /// Build the table. Cost is about `NUM_CLASSES^2 / 2 * samples_per_pair` showdowns.
    pub fn build(samples_per_pair: u32, seed: u64) -> PreflopTable {
        let hands: Vec<Vec<ps_core::Hand>> = (0..NUM_CLASSES).map(class_hands).collect();
        let pairs: Vec<(usize, usize)> =
            (0..NUM_CLASSES).flat_map(|a| (a..NUM_CLASSES).map(move |b| (a, b))).collect();

        let vals: Vec<f32> = pairs
            .par_iter()
            .map(|&(a, b)| {
                if a == b {
                    return 0.5; // exactly symmetric
                }
                let mut rng = Rng::new(seed, (a * NUM_CLASSES + b) as u64);
                let (ha, hb) = (&hands[a], &hands[b]);
                let mut total = 0.0f64;
                let mut deck = [0u8; 52];
                for _ in 0..samples_per_pair {
                    let (x, y) = loop {
                        let x = ha[rng.below(ha.len())];
                        let y = hb[rng.below(hb.len())];
                        if x.mask() & y.mask() == 0 {
                            break (x.mask(), y.mask());
                        }
                    };
                    let used = x | y;
                    let mut len = 0;
                    for c in 0..52u8 {
                        if used & (1u64 << c) == 0 {
                            deck[len] = c;
                            len += 1;
                        }
                    }
                    let mut board = 0u64;
                    for _ in 0..5 {
                        let j = rng.below(len);
                        board |= 1u64 << deck[j];
                        len -= 1;
                        deck.swap(j, len);
                    }
                    let (sa, sb) = (evaluate(x | board), evaluate(y | board));
                    total += match sa.cmp(&sb) {
                        std::cmp::Ordering::Greater => 1.0,
                        std::cmp::Ordering::Equal => 0.5,
                        std::cmp::Ordering::Less => 0.0,
                    };
                }
                (total / samples_per_pair as f64) as f32
            })
            .collect();

        let mut equity = vec![0.5f32; NUM_CLASSES * NUM_CLASSES];
        for (&(a, b), &v) in pairs.iter().zip(&vals) {
            equity[a * NUM_CLASSES + b] = v;
            equity[b * NUM_CLASSES + a] = if a == b { 0.5 } else { 1.0 - v };
        }
        PreflopTable { equity, samples_per_pair, seed }
    }

    /// Compact little-endian binary: magic, version, n, samples, seed, n*n f32.
    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let mut buf = Vec::with_capacity(24 + self.equity.len() * 4);
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        buf.extend_from_slice(&(NUM_CLASSES as u32).to_le_bytes());
        buf.extend_from_slice(&self.samples_per_pair.to_le_bytes());
        buf.extend_from_slice(&self.seed.to_le_bytes());
        for v in &self.equity {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::File::create(path)?.write_all(&buf)
    }

    pub fn load(path: impl AsRef<Path>) -> std::io::Result<PreflopTable> {
        let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
        let mut buf = Vec::new();
        std::fs::File::open(path)?.read_to_end(&mut buf)?;
        if buf.len() < 24 || &buf[0..4] != MAGIC {
            return Err(bad("not a preflop equity table"));
        }
        let u32_at = |i: usize| u32::from_le_bytes(buf[i..i + 4].try_into().unwrap());
        if u32_at(4) != VERSION || u32_at(8) as usize != NUM_CLASSES {
            return Err(bad("unsupported table version or size"));
        }
        let samples_per_pair = u32_at(12);
        let seed = u64::from_le_bytes(buf[16..24].try_into().unwrap());
        let n = NUM_CLASSES * NUM_CLASSES;
        if buf.len() != 24 + n * 4 {
            return Err(bad("truncated table"));
        }
        let equity = (0..n).map(|i| f32::from_le_bytes(buf[24 + 4 * i..28 + 4 * i].try_into().unwrap())).collect();
        Ok(PreflopTable { equity, samples_per_pair, seed })
    }
}
