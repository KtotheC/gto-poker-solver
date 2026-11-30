//! Multiway equity: exact enumeration or seeded, parallel Monte Carlo.
//!
//! Each player is a specific hand or a weighted [`Range`]. Hole cards are
//! always mutually disjoint and disjoint from the board and dead cards; the
//! joint distribution over hole-card assignments is proportional to the
//! product of the range weights over the non-conflicting assignments.
//! Pots are split evenly among all tied best hands.

use ps_core::eval::evaluate;
use ps_core::{cards_mask, parse_cards, Card, Hand, Range, NUM_HANDS};
use rayon::prelude::*;

use crate::rng::Rng;

pub const MAX_PLAYERS: usize = 9;

#[derive(Clone, Debug)]
pub enum Player {
    Hand(Hand),
    Range(Range),
}

/// Parse `AsKs` (a hand) or a range string such as `QQ+,AK`. A bare
/// 4-character specific combo is a hand; everything else is a range.
pub fn parse_player(s: &str) -> Result<Player, String> {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if t.len() == 4 && !t.contains(',') && !t.contains(':') && !t.contains('-') && !t.contains('+') {
        if let Ok(c) = parse_cards(&t) {
            return Ok(Player::Hand(Hand::new(c[0], c[1])));
        }
    }
    let r = Range::parse(&t)?;
    if r.num_combos() <= 0.0 {
        return Err(format!("range '{s}' is empty"));
    }
    Ok(Player::Range(r))
}

#[derive(Clone, Debug)]
pub struct EquityConfig {
    /// Use exact enumeration when `assignments * runouts` is at most this.
    pub exact_threshold: u64,
    /// Always enumerate exactly, regardless of cost.
    pub force_exact: bool,
    /// Monte Carlo sample count (hole-card assignment + runout per sample).
    pub samples: u64,
    pub seed: u64,
}

impl Default for EquityConfig {
    fn default() -> Self {
        EquityConfig { exact_threshold: 3_000_000, force_exact: false, samples: 400_000, seed: 0x5EED }
    }
}

#[derive(Clone, Debug)]
pub struct EquityResult {
    /// Per-player equity: win probability plus tie share. Sums to 1.
    pub equity: Vec<f64>,
    /// Standard error of each equity (0 when exact).
    pub std_err: Vec<f64>,
    pub exact: bool,
    /// Boards x assignments enumerated (exact) or samples drawn (MC).
    pub work: u64,
}

/// Split-pot share of each player for the given strengths.
#[inline]
fn shares(strengths: &[u32], out: &mut [f64]) {
    let best = *strengths.iter().max().unwrap();
    let k = strengths.iter().filter(|&&s| s == best).count() as f64;
    for (o, &s) in out.iter_mut().zip(strengths) {
        *o = if s == best { 1.0 / k } else { 0.0 };
    }
}

struct Entry {
    mask: u64,
    weight: f64,
}

fn binom(n: u64, k: u64) -> u64 {
    let mut r: u128 = 1;
    for i in 0..k {
        r = r * (n - i) as u128 / (i + 1) as u128;
    }
    r.min(u64::MAX as u128) as u64
}

/// Count disjoint assignments, stopping once `cap` is exceeded.
fn count_assignments(lists: &[Vec<Entry>], p: usize, used: u64, count: &mut u64, cap: u64) {
    if *count > cap {
        return;
    }
    if p == lists.len() {
        *count += 1;
        return;
    }
    for e in &lists[p] {
        if e.mask & used == 0 {
            count_assignments(lists, p + 1, used | e.mask, count, cap);
            if *count > cap {
                return;
            }
        }
    }
}

/// Compute equities. `board` has 0..=5 cards; `dead` cards are removed from the deck.
pub fn equity(players: &[Player], board: &[Card], dead: &[Card], cfg: &EquityConfig) -> Result<EquityResult, String> {
    let n = players.len();
    if !(2..=MAX_PLAYERS).contains(&n) {
        return Err(format!("need 2 to {MAX_PLAYERS} players, got {n}"));
    }
    if board.len() > 5 {
        return Err("board has more than 5 cards".into());
    }
    let board_mask = cards_mask(board);
    let dead_mask = cards_mask(dead);
    if board_mask.count_ones() as usize != board.len() {
        return Err("duplicate card on board".into());
    }
    if board_mask & dead_mask != 0 {
        return Err("a dead card is also on the board".into());
    }
    let blocked = board_mask | dead_mask;

    let all = Hand::all();
    let mut lists: Vec<Vec<Entry>> = Vec::with_capacity(n);
    for (i, p) in players.iter().enumerate() {
        let l: Vec<Entry> = match p {
            Player::Hand(h) => {
                if h.mask() & blocked != 0 {
                    return Err(format!("player {} hand {h} conflicts with the board or dead cards", i + 1));
                }
                vec![Entry { mask: h.mask(), weight: 1.0 }]
            }
            Player::Range(r) => {
                if r.weights.len() != NUM_HANDS {
                    return Err("range has wrong size".into());
                }
                all.iter()
                    .zip(&r.weights)
                    .filter(|(h, &w)| w > 0.0 && h.mask() & blocked == 0)
                    .map(|(h, &w)| Entry { mask: h.mask(), weight: w as f64 })
                    .collect()
            }
        };
        if l.is_empty() {
            return Err(format!("player {} has no live combos", i + 1));
        }
        lists.push(l);
    }

    let needed = 5 - board.len();
    let deck_after = (52 - blocked.count_ones() as u64).saturating_sub(2 * n as u64);
    if deck_after < needed as u64 {
        return Err("not enough cards left in the deck".into());
    }
    let runouts = binom(deck_after, needed as u64);

    let cap = if cfg.force_exact { u64::MAX - 1 } else { cfg.exact_threshold / runouts.max(1) };
    let mut count = 0u64;
    count_assignments(&lists, 0, 0, &mut count, cap);
    if count == 0 {
        return Err("no non-conflicting hole-card assignment exists".into());
    }
    let exact = cfg.force_exact || count.saturating_mul(runouts) <= cfg.exact_threshold;
    if exact {
        Ok(exact_equity(&lists, blocked, board_mask, needed, count.saturating_mul(runouts)))
    } else {
        Ok(mc_equity(&lists, blocked, board_mask, needed, cfg))
    }
}

// ---------------------------------------------------------------- exact

struct Acc {
    sum: [f64; MAX_PLAYERS],
    wsum: f64,
}

fn exact_equity(lists: &[Vec<Entry>], blocked: u64, board_mask: u64, needed: usize, work: u64) -> EquityResult {
    let n = lists.len();
    // Work units: (first-player hand, optional lowest runout card).
    let first_cards: Vec<Option<u8>> = if needed == 0 {
        vec![None]
    } else {
        (0..52u8).filter(|&c| blocked & (1u64 << c) == 0).map(Some).collect()
    };
    let units: Vec<(usize, Option<u8>)> =
        (0..lists[0].len()).flat_map(|i| first_cards.iter().map(move |&c| (i, c))).collect();

    let acc = units
        .par_iter()
        .map(|&(i0, fc)| {
            let mut acc = Acc { sum: [0.0; MAX_PLAYERS], wsum: 0.0 };
            let mut masks = [0u64; MAX_PLAYERS];
            masks[0] = lists[0][i0].mask;
            let ctx = Ctx { lists, blocked, board_mask, needed, first: fc };
            ctx.rec_assign(1, lists[0][i0].mask, lists[0][i0].weight, &mut masks, &mut acc);
            acc
        })
        .reduce(
            || Acc { sum: [0.0; MAX_PLAYERS], wsum: 0.0 },
            |mut a, b| {
                for k in 0..MAX_PLAYERS {
                    a.sum[k] += b.sum[k];
                }
                a.wsum += b.wsum;
                a
            },
        );
    EquityResult {
        equity: (0..n).map(|k| acc.sum[k] / acc.wsum).collect(),
        std_err: vec![0.0; n],
        exact: true,
        work,
    }
}

struct Ctx<'a> {
    lists: &'a [Vec<Entry>],
    blocked: u64,
    board_mask: u64,
    needed: usize,
    first: Option<u8>,
}

impl Ctx<'_> {
    fn rec_assign(&self, p: usize, used: u64, weight: f64, masks: &mut [u64; MAX_PLAYERS], acc: &mut Acc) {
        let n = self.lists.len();
        if p < n {
            for e in &self.lists[p] {
                if e.mask & used == 0 {
                    masks[p] = e.mask;
                    self.rec_assign(p + 1, used | e.mask, weight * e.weight, masks, acc);
                }
            }
            return;
        }
        // Full assignment: enumerate runouts whose lowest card is `first`.
        let dead = self.blocked | used;
        let mut local = [0.0f64; MAX_PLAYERS];
        let mut count = 0u64;
        let mut strengths = [0u32; MAX_PLAYERS];
        let mut sh = [0.0f64; MAX_PLAYERS];
        let board_mask = self.board_mask;
        let mut eval_runout = |run: u64| {
            let full = board_mask | run;
            for k in 0..n {
                strengths[k] = evaluate(masks[k] | full);
            }
            shares(&strengths[..n], &mut sh[..n]);
            for k in 0..n {
                local[k] += sh[k];
            }
            count += 1;
        };
        match self.first {
            None => eval_runout(0),
            Some(c) => {
                if dead & (1u64 << c) != 0 {
                    return;
                }
                let avail: Vec<u8> = (c + 1..52).filter(|&x| dead & (1u64 << x) == 0).collect();
                rec_runout(&avail, 0, self.needed - 1, 1u64 << c, &mut eval_runout);
            }
        }
        for k in 0..n {
            acc.sum[k] += weight * local[k];
        }
        acc.wsum += weight * count as f64;
    }
}

fn rec_runout(avail: &[u8], start: usize, left: usize, mask: u64, f: &mut impl FnMut(u64)) {
    if left == 0 {
        f(mask);
        return;
    }
    for i in start..avail.len() {
        if avail.len() - i < left {
            break;
        }
        rec_runout(avail, i + 1, left - 1, mask | (1u64 << avail[i]), f);
    }
}

// ----------------------------------------------------------- Monte Carlo

const CHUNK: u64 = 4096;

struct Sampler {
    masks: Vec<u64>,
    /// Cumulative normalised weights.
    cum: Vec<f64>,
}

fn mc_equity(lists: &[Vec<Entry>], blocked: u64, board_mask: u64, needed: usize, cfg: &EquityConfig) -> EquityResult {
    let n = lists.len();
    let samplers: Vec<Sampler> = lists
        .iter()
        .map(|l| {
            let total: f64 = l.iter().map(|e| e.weight).sum();
            let mut acc = 0.0;
            let cum = l
                .iter()
                .map(|e| {
                    acc += e.weight / total;
                    acc
                })
                .collect();
            Sampler { masks: l.iter().map(|e| e.mask).collect(), cum }
        })
        .collect();
    let deck: Vec<u8> = (0..52u8).filter(|&c| blocked & (1u64 << c) == 0).collect();
    let samples = cfg.samples.max(1);
    let chunks = samples.div_ceil(CHUNK);

    // Deterministic: each chunk has its own stream; results are combined in order.
    let parts: Vec<([f64; MAX_PLAYERS], [f64; MAX_PLAYERS])> = (0..chunks)
        .into_par_iter()
        .map(|ci| {
            let mut rng = Rng::new(cfg.seed, ci);
            let m = CHUNK.min(samples - ci * CHUNK);
            let mut sum = [0.0f64; MAX_PLAYERS];
            let mut sq = [0.0f64; MAX_PLAYERS];
            let mut masks = [0u64; MAX_PLAYERS];
            let mut strengths = [0u32; MAX_PLAYERS];
            let mut sh = [0.0f64; MAX_PLAYERS];
            let mut pool = deck.clone();
            for _ in 0..m {
                // Rejection-sample a disjoint assignment (exact conditional distribution).
                let used = loop {
                    let mut used = 0u64;
                    let mut ok = true;
                    for (k, s) in samplers.iter().enumerate() {
                        let u = rng.next_f64();
                        let idx = s.cum.partition_point(|&c| c <= u).min(s.masks.len() - 1);
                        let mk = s.masks[idx];
                        if mk & used != 0 {
                            ok = false;
                            break;
                        }
                        used |= mk;
                        masks[k] = mk;
                    }
                    if ok {
                        break used;
                    }
                };
                // Partial Fisher-Yates over the deck; cards held by players are skipped.
                let mut run = 0u64;
                let mut taken = 0;
                let mut len = pool.len();
                while taken < needed {
                    let j = rng.below(len);
                    let c = pool[j];
                    len -= 1;
                    pool.swap(j, len);
                    if used & (1u64 << c) == 0 {
                        run |= 1u64 << c;
                        taken += 1;
                    }
                }
                let full = board_mask | run;
                for k in 0..n {
                    strengths[k] = evaluate(masks[k] | full);
                }
                shares(&strengths[..n], &mut sh[..n]);
                for k in 0..n {
                    sum[k] += sh[k];
                    sq[k] += sh[k] * sh[k];
                }
            }
            (sum, sq)
        })
        .collect();

    let mut sum = [0.0f64; MAX_PLAYERS];
    let mut sq = [0.0f64; MAX_PLAYERS];
    for (s, q) in &parts {
        for k in 0..MAX_PLAYERS {
            sum[k] += s[k];
            sq[k] += q[k];
        }
    }
    let nn = samples as f64;
    let mut eq = Vec::with_capacity(n);
    let mut se = Vec::with_capacity(n);
    for k in 0..n {
        let mean = sum[k] / nn;
        let var = (sq[k] / nn - mean * mean).max(0.0) * nn / (nn - 1.0).max(1.0);
        eq.push(mean);
        se.push((var / nn).sqrt());
    }
    EquityResult { equity: eq, std_err: se, exact: false, work: samples }
}
