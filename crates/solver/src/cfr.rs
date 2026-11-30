//! Vectorised Discounted CFR traversals and terminal evaluation.
//!
//! The hot path performs no heap allocation: every traversal writes its
//! result into a caller-provided `out` slice and carves temporaries (current
//! strategy, child values, masked reaches) off a scratch slice that is passed
//! down the recursion. Parallel tasks (chance nodes and large action nodes)
//! borrow a full-size scratch buffer from a per-thread pool.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};

use rayon::prelude::*;

use crate::solver::{Ctx, ShowdownSide, ShowdownTable};
use crate::tree::{ActionNode, ChanceNode, Node, Terminal};

/// Upper bound on hands per player (C(52,2)); sizes the stack buffers.
pub(crate) const MAX_HANDS: usize = 1326;

/// Subtrees with at least this many terminal nodes fork their children as
/// parallel tasks; smaller ones run sequentially to avoid tiny tasks.
static PAR_MIN_WORK: AtomicU32 = AtomicU32::new(4096);

/// Per-iteration DCFR discount factors (alpha = 1.5, beta = 0, gamma = 2).
pub(crate) struct Disc {
    pub pos: f32,
    pub neg: f32,
    pub strat: f32,
}

impl Disc {
    /// Factors applied to totals accumulated through iteration `t - 1`.
    pub fn new(t: u32) -> Disc {
        let prev = (t.max(1) - 1) as f64;
        let a = prev.powf(1.5);
        Disc {
            pos: (a / (a + 1.0)) as f32,
            neg: 0.5,
            strat: (prev / (prev + 1.0)).powi(2) as f32,
        }
    }
}

// ---------------------------------------------------------------------------
// Scratch memory
// ---------------------------------------------------------------------------

thread_local! {
    static POOL: RefCell<Vec<Vec<f32>>> = const { RefCell::new(Vec::new()) };
}

/// Run `f` with a scratch buffer of at least `len` floats taken from this
/// thread's pool (contents unspecified). Safe under rayon work stealing since
/// buffers are owned while in use.
fn with_scratch<R>(len: usize, f: impl FnOnce(&mut [f32]) -> R) -> R {
    crate::solver::flush_denormals();
    let mut buf = POOL.with(|p| p.borrow_mut().pop()).unwrap_or_default();
    if buf.len() < len {
        buf.resize(len, 0.0);
    }
    let r = f(&mut buf[..len]);
    POOL.with(|p| p.borrow_mut().push(buf));
    r
}

/// Split `n` floats off the front of the scratch slice.
#[inline]
fn take<'a>(s: &mut &'a mut [f32], n: usize) -> &'a mut [f32] {
    let (a, b) = std::mem::take(s).split_at_mut(n);
    *s = b;
    a
}

/// Scratch floats needed by a sequential traversal of `node` (conservative:
/// uses the larger hand count for both players).
pub(crate) fn scratch_need(node: &Node, m: usize) -> usize {
    match node {
        Node::Terminal(_) => 0,
        Node::Chance(c) => 3 * m + c.children.iter().map(|n| scratch_need(n, m)).max().unwrap_or(0),
        Node::Action(a) => {
            (2 * a.actions.len() + 2) * m + a.children.iter().map(|n| scratch_need(n, m)).max().unwrap_or(0)
        }
    }
}

/// The traversal code is instantiated twice: once for baseline x86-64 and once
/// compiled with AVX2 enabled (identical IEEE semantics, no FMA, so results
/// are bit-for-bit the same). The AVX2 copy is picked at run time.
macro_rules! engine {
    ($modname:ident, $(#[$attr:meta])*) => {
        #[allow(clippy::too_many_arguments)]
        #[allow(dead_code)]
        pub(crate) mod $modname {
            use super::*;
    // ---------------------------------------------------------------------------
    // Strategy helpers
    // ---------------------------------------------------------------------------

    /// Regret matching: current strategy `[action][hand]` from cumulative regrets.
        $(#[$attr])*
    pub(crate) fn regret_match_into(regrets: &[f32], na: usize, n: usize, out: &mut [f32], den: &mut [f32]) {
        normalise_into(regrets, na, n, true, out, den)
    }

    /// Average strategy `[action][hand]` from cumulative strategy weights.
        $(#[$attr])*
    pub(crate) fn average_strategy_into(a: &ActionNode, n: usize, out: &mut [f32], den: &mut [f32]) {
        normalise_into(&a.strat_sum, a.actions.len(), n, false, out, den)
    }

    /// Allocating convenience wrapper (used off the hot path).
        $(#[$attr])*
    pub(crate) fn average_strategy(a: &ActionNode, n: usize) -> Vec<f32> {
        let mut out = vec![0f32; a.actions.len() * n];
        let mut den = vec![0f32; n];
        average_strategy_into(a, n, &mut out, &mut den);
        out
    }

        $(#[$attr])*
    fn normalise_into(v: &[f32], na: usize, n: usize, clamp: bool, out: &mut [f32], den: &mut [f32]) {
        let v = &v[..na * n];
        let out = &mut out[..na * n];
        let den = &mut den[..n];
        if clamp {
            for (o, &x) in out[..n].iter_mut().zip(&v[..n]) {
                *o = x.max(0.0);
            }
            den.copy_from_slice(&out[..n]);
            for i in 1..na {
                let (row, src) = (&mut out[i * n..(i + 1) * n], &v[i * n..(i + 1) * n]);
                for ((o, &x), d) in row.iter_mut().zip(src).zip(den.iter_mut()) {
                    let x = x.max(0.0);
                    *o = x;
                    *d += x;
                }
            }
        } else {
            out[..n].copy_from_slice(&v[..n]);
            den.copy_from_slice(&v[..n]);
            for i in 1..na {
                for ((o, &x), d) in out[i * n..(i + 1) * n].iter_mut().zip(&v[i * n..(i + 1) * n]).zip(den.iter_mut()) {
                    *o = x;
                    *d += x;
                }
            }
        }
        let uniform = 1.0 / na as f32;
        for row in out.chunks_exact_mut(n) {
            for (o, &d) in row.iter_mut().zip(den.iter()) {
                *o = if d > 0.0 { *o / d } else { uniform };
            }
        }
    }

    /// `out[h] = reach[h]` unless the hand shares a card with `card`.
    #[inline]
        $(#[$attr])*
    fn mask_into(out: &mut [f32], reach: &[f32], masks: &[u64], card: u64) {
        for ((o, &r), &m) in out.iter_mut().zip(reach).zip(masks) {
            *o = if m & card != 0 { 0.0 } else { r };
        }
    }

    #[inline]
        $(#[$attr])*
    fn all_zero(x: &[f32]) -> bool {
        x.iter().all(|&v| v == 0.0)
    }

    #[inline]
        $(#[$attr])*
    fn mul_into(out: &mut [f32], a: &[f32], b: &[f32]) {
        for ((o, &x), &y) in out.iter_mut().zip(a).zip(b) {
            *o = x * y;
        }
    }

    /// `acc[h] += v[h]` for hands that do not conflict with `card`.
    #[inline]
        $(#[$attr])*
    fn add_unmasked(acc: &mut [f32], v: &[f32], masks: &[u64], card: u64) {
        for ((a, &x), &m) in acc.iter_mut().zip(v).zip(masks) {
            if m & card == 0 {
                *a += x;
            }
        }
    }

    #[inline]
        $(#[$attr])*
    fn add_assign(acc: &mut [f32], v: &[f32]) {
        for (a, &x) in acc.iter_mut().zip(v) {
            *a += x;
        }
    }

        $(#[$attr])*
    fn par_chance(c: &ChanceNode) -> bool {
        c.work >= PAR_MIN_WORK.load(Ordering::Relaxed)
    }

    // ---------------------------------------------------------------------------
    // Training traversal
    // ---------------------------------------------------------------------------

    /// Update pass for a subtree the opponent can never reach this iteration
    /// (all values zero): apply the regret discount and accumulate `p`'s
    /// average strategy, without evaluating any terminal. Skipped entirely
    /// when `p` cannot reach it either; the discount step those nodes then
    /// miss is harmless (their sums receive no new weight this iteration).
    $(#[$attr])*
    fn strategy_only(ctx: &Ctx, node: &mut Node, p: usize, reach_p: &[f32], d: &Disc, scr: &mut [f32]) {
        let n = ctx.hands[p].len();
        match node {
            Node::Terminal(_) => {}
            _ if all_zero(reach_p) => {}
            Node::Chance(c) => {
                let mut s = scr;
                let rp = take(&mut s, n);
                for (card, child) in c.cards.iter().zip(c.children.iter_mut()) {
                    mask_into(rp, reach_p, &ctx.hand_masks[p], card.mask());
                    strategy_only(ctx, child, p, rp, d, s);
                }
            }
            Node::Action(a) if a.player == p => {
                let na = a.actions.len();
                let mut s = scr;
                let strat = take(&mut s, na * n);
                let den = take(&mut s, n);
                let rp = take(&mut s, n);
                regret_match_into(&a.regrets, na, n, strat, den);
                for i in 0..na {
                    let sr = &strat[i * n..(i + 1) * n];
                    for r in a.regrets[i * n..(i + 1) * n].iter_mut() {
                        *r *= if *r > 0.0 { d.pos } else { d.neg };
                    }
                    for ((sm, &rp), &x) in a.strat_sum[i * n..(i + 1) * n].iter_mut().zip(reach_p).zip(sr) {
                        *sm = *sm * d.strat + rp * x;
                    }
                }
                for (i, child) in a.children.iter_mut().enumerate() {
                    mul_into(rp, reach_p, &strat[i * n..(i + 1) * n]);
                    strategy_only(ctx, child, p, rp, d, s);
                }
            }
            Node::Action(a) => {
                for child in a.children.iter_mut() {
                    strategy_only(ctx, child, p, reach_p, d, scr);
                }
            }
        }
    }

    /// One CFR pass for player `p`. Writes counterfactual values for each of
    /// `p`'s hands (unnormalised: weighted by opponent reach) into `out`.
    ///
    /// If the opponent's reach is zero for every hand, all values in the subtree
    /// are zero and it is skipped. Regrets and strategy sums below it then miss
    /// one discount step for this iteration, which is harmless (they carry no
    /// new information this iteration either).
        $(#[$attr])*
    pub(crate) fn cfr(
        ctx: &Ctx,
        node: &mut Node,
        p: usize,
        reach_p: &[f32],
        reach_o: &[f32],
        d: &Disc,
        out: &mut [f32],
        scr: &mut [f32],
    ) {
        let n = ctx.hands[p].len();
        let no = ctx.hands[1 - p].len();
        let out = &mut out[..n];
        if let Node::Terminal(t) = node {
            terminal_cfv(ctx, t, p, reach_o, out);
            return;
        }
        if all_zero(reach_o) {
            // Every value below is zero. Regrets only need their discount
            // (exactly what the full update would do), but average-strategy
            // sums still accrue wherever `p` itself can reach.
            out.fill(0.0);
            strategy_only(ctx, node, p, reach_p, d, scr);
            return;
        }
        match node {
            Node::Terminal(_) => unreachable!(),
            Node::Chance(c) => {
                let k = 1.0 / (c.deck_left - 4) as f32;
                let (mp, mo) = (&ctx.hand_masks[p], &ctx.hand_masks[1 - p]);
                if par_chance(c) {
                    let len = ctx.scratch_len + 3 * ctx.max_hands;
                    let sum = c
                        .cards
                        .par_iter()
                        .zip(c.children.par_iter_mut())
                        .fold(
                            || vec![0f32; n],
                            |mut acc, (card, child)| {
                                let m = card.mask();
                                with_scratch(len, |buf| {
                                    let mut s: &mut [f32] = buf;
                                    let rp = take(&mut s, n);
                                    let ro = take(&mut s, no);
                                    let v = take(&mut s, n);
                                    mask_into(rp, reach_p, mp, m);
                                    mask_into(ro, reach_o, mo, m);
                                    cfr(ctx, child, p, rp, ro, d, v, s);
                                    add_unmasked(&mut acc, v, mp, m);
                                });
                                acc
                            },
                        )
                        .reduce(
                            || vec![0f32; n],
                            |mut a, b| {
                                add_assign(&mut a, &b);
                                a
                            },
                        );
                    for (o, x) in out.iter_mut().zip(sum) {
                        *o = x * k;
                    }
                } else {
                    let mut s = scr;
                    let rp = take(&mut s, n);
                    let ro = take(&mut s, no);
                    let v = take(&mut s, n);
                    out.fill(0.0);
                    for (card, child) in c.cards.iter().zip(c.children.iter_mut()) {
                        let m = card.mask();
                        mask_into(rp, reach_p, mp, m);
                        mask_into(ro, reach_o, mo, m);
                        cfr(ctx, child, p, rp, ro, d, v, s);
                        add_unmasked(out, v, mp, m);
                    }
                    for o in out.iter_mut() {
                        *o *= k;
                    }
                }
            }
            Node::Action(a) if a.player == p => {
                let na = a.actions.len();
                let par = a.work >= PAR_MIN_WORK.load(Ordering::Relaxed);
                let mut s = scr;
                let strat = take(&mut s, na * n);
                let vals = take(&mut s, na * n);
                let den = take(&mut s, n);
                regret_match_into(&a.regrets, na, n, strat, den);
                if par {
                    let len = ctx.scratch_len + 3 * ctx.max_hands;
                    let strat = &*strat;
                    vals.par_chunks_mut(n)
                        .zip(a.children.par_iter_mut())
                        .enumerate()
                        .for_each(|(i, (v, child))| {
                            with_scratch(len, |buf| {
                                let mut s: &mut [f32] = buf;
                                let rp = take(&mut s, n);
                                mul_into(rp, reach_p, &strat[i * n..(i + 1) * n]);
                                cfr(ctx, child, p, rp, reach_o, d, v, s);
                            });
                        });
                } else {
                    let rp = take(&mut s, n);
                    for (i, child) in a.children.iter_mut().enumerate() {
                        mul_into(rp, reach_p, &strat[i * n..(i + 1) * n]);
                        cfr(ctx, child, p, rp, reach_o, d, &mut vals[i * n..(i + 1) * n], s);
                    }
                }
                out.fill(0.0);
                for (sr, v) in strat.chunks_exact(n).zip(vals.chunks_exact(n)) {
                    for ((o, &x), &y) in out.iter_mut().zip(sr).zip(v) {
                        *o += x * y;
                    }
                }
                let out = &*out;
                for i in 0..na {
                    let v = &vals[i * n..(i + 1) * n];
                    let sr = &strat[i * n..(i + 1) * n];
                    let regs = &mut a.regrets[i * n..(i + 1) * n];
                    for ((r, &x), &cv) in regs.iter_mut().zip(v).zip(out) {
                        let old = *r;
                        *r = old * if old > 0.0 { d.pos } else { d.neg } + x - cv;
                    }
                    let sums = &mut a.strat_sum[i * n..(i + 1) * n];
                    for ((sm, &rp), &x) in sums.iter_mut().zip(reach_p).zip(sr) {
                        *sm = *sm * d.strat + rp * x;
                    }
                }
            }
            Node::Action(a) => {
                let na = a.actions.len();
                let par = a.work >= PAR_MIN_WORK.load(Ordering::Relaxed);
                let mut s = scr;
                let strat = take(&mut s, na * no);
                let vals = take(&mut s, na * n);
                let den = take(&mut s, no);
                regret_match_into(&a.regrets, na, no, strat, den);
                if par {
                    let len = ctx.scratch_len + 3 * ctx.max_hands;
                    let strat = &*strat;
                    vals.par_chunks_mut(n)
                        .zip(a.children.par_iter_mut())
                        .enumerate()
                        .for_each(|(i, (v, child))| {
                            with_scratch(len, |buf| {
                                let mut s: &mut [f32] = buf;
                                let ro = take(&mut s, no);
                                mul_into(ro, reach_o, &strat[i * no..(i + 1) * no]);
                                cfr(ctx, child, p, reach_p, ro, d, v, s);
                            });
                        });
                } else {
                    let ro = take(&mut s, no);
                    for (i, child) in a.children.iter_mut().enumerate() {
                        mul_into(ro, reach_o, &strat[i * no..(i + 1) * no]);
                        cfr(ctx, child, p, reach_p, ro, d, &mut vals[i * n..(i + 1) * n], s);
                    }
                }
                out.fill(0.0);
                for v in vals.chunks_exact(n) {
                    add_assign(out, v);
                }
            }
        }
    }

    // ---------------------------------------------------------------------------
    // Evaluation (best response / average strategy)
    // ---------------------------------------------------------------------------

    /// Counterfactual values for `p` when `p` plays a best response
    /// (`best_response = true`) or the average strategy, against the
    /// opponent's average strategy. Written into `out`.
        $(#[$attr])*
    pub(crate) fn evaluate(
        ctx: &Ctx,
        node: &Node,
        p: usize,
        reach_o: &[f32],
        best_response: bool,
        out: &mut [f32],
        scr: &mut [f32],
    ) {
        let n = ctx.hands[p].len();
        let no = ctx.hands[1 - p].len();
        let out = &mut out[..n];
        if let Node::Terminal(t) = node {
            terminal_cfv(ctx, t, p, reach_o, out);
            return;
        }
        if all_zero(reach_o) {
            out.fill(0.0);
            return;
        }
        match node {
            Node::Terminal(_) => unreachable!(),
            Node::Chance(c) => {
                let k = 1.0 / (c.deck_left - 4) as f32;
                let (mp, mo) = (&ctx.hand_masks[p], &ctx.hand_masks[1 - p]);
                if par_chance(c) {
                    let len = ctx.scratch_len + 3 * ctx.max_hands;
                    let sum = c
                        .cards
                        .par_iter()
                        .zip(c.children.par_iter())
                        .fold(
                            || vec![0f32; n],
                            |mut acc, (card, child)| {
                                let m = card.mask();
                                with_scratch(len, |buf| {
                                    let mut s: &mut [f32] = buf;
                                    let ro = take(&mut s, no);
                                    let v = take(&mut s, n);
                                    mask_into(ro, reach_o, mo, m);
                                    evaluate(ctx, child, p, ro, best_response, v, s);
                                    add_unmasked(&mut acc, v, mp, m);
                                });
                                acc
                            },
                        )
                        .reduce(
                            || vec![0f32; n],
                            |mut a, b| {
                                add_assign(&mut a, &b);
                                a
                            },
                        );
                    for (o, x) in out.iter_mut().zip(sum) {
                        *o = x * k;
                    }
                } else {
                    let mut s = scr;
                    let ro = take(&mut s, no);
                    let v = take(&mut s, n);
                    out.fill(0.0);
                    for (card, child) in c.cards.iter().zip(c.children.iter()) {
                        let m = card.mask();
                        mask_into(ro, reach_o, mo, m);
                        evaluate(ctx, child, p, ro, best_response, v, s);
                        add_unmasked(out, v, mp, m);
                    }
                    for o in out.iter_mut() {
                        *o *= k;
                    }
                }
            }
            Node::Action(a) => {
                let mine = a.player == p;
                let na = a.actions.len();
                let par = a.work >= PAR_MIN_WORK.load(Ordering::Relaxed);
                let sn = if mine { n } else { no };
                let mut s = scr;
                let strat = take(&mut s, na * sn);
                let vals = take(&mut s, na * n);
                let den = take(&mut s, sn);
                average_strategy_into(a, sn, strat, den);
                if par {
                    let len = ctx.scratch_len + 3 * ctx.max_hands;
                    let strat = &*strat;
                    vals.par_chunks_mut(n)
                        .zip(a.children.par_iter())
                        .enumerate()
                        .for_each(|(i, (v, child))| {
                            with_scratch(len, |buf| {
                                let mut s: &mut [f32] = buf;
                                if mine {
                                    evaluate(ctx, child, p, reach_o, best_response, v, s);
                                } else {
                                    let ro = take(&mut s, no);
                                    mul_into(ro, reach_o, &strat[i * no..(i + 1) * no]);
                                    evaluate(ctx, child, p, ro, best_response, v, s);
                                }
                            });
                        });
                } else if mine {
                    for (i, child) in a.children.iter().enumerate() {
                        evaluate(ctx, child, p, reach_o, best_response, &mut vals[i * n..(i + 1) * n], s);
                    }
                } else {
                    let ro = take(&mut s, no);
                    for (i, child) in a.children.iter().enumerate() {
                        mul_into(ro, reach_o, &strat[i * no..(i + 1) * no]);
                        evaluate(ctx, child, p, ro, best_response, &mut vals[i * n..(i + 1) * n], s);
                    }
                }
                if !mine {
                    out.fill(0.0);
                    for v in vals.chunks_exact(n) {
                        add_assign(out, v);
                    }
                } else if best_response {
                    out.copy_from_slice(&vals[..n]);
                    for v in vals.chunks_exact(n).skip(1) {
                        for (o, &x) in out.iter_mut().zip(v) {
                            *o = o.max(x);
                        }
                    }
                } else {
                    out.fill(0.0);
                    for (sr, v) in strat.chunks_exact(n).zip(vals.chunks_exact(n)) {
                        for ((o, &x), &y) in out.iter_mut().zip(sr).zip(v) {
                            *o += x * y;
                        }
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------------------
    // Terminals
    // ---------------------------------------------------------------------------

        $(#[$attr])*
    fn terminal_cfv(ctx: &Ctx, t: &Terminal, p: usize, reach_o: &[f32], out: &mut [f32]) {
        let pot = ctx.starting_pot;
        match *t {
            Terminal::Fold { folder, folder_contrib } => {
                let payoff = if folder == p { -folder_contrib } else { pot + folder_contrib };
                fold_cfv(ctx, p, reach_o, payoff, out);
            }
            Terminal::Showdown { contrib, table } => {
                showdown_cfv(&ctx.tables[table], p, reach_o, pot + contrib, -contrib, pot * 0.5, out)
            }
        }
    }

    /// For each of `p`'s hands: `payoff` times the opponent reach that does not
    /// share a card with it.
        $(#[$attr])*
    pub(crate) fn fold_cfv(ctx: &Ctx, p: usize, reach_o: &[f32], payoff: f32, out: &mut [f32]) {
        let o = 1 - p;
        let mut total = 0f64;
        let mut card = [0f64; 52];
        for (&r, &(c1, c2)) in reach_o.iter().zip(&ctx.hand_cards[o]) {
            let r = r as f64;
            total += r;
            card[c1 as usize] += r;
            card[c2 as usize] += r;
        }
        let payoff = payoff as f64;
        for ((o, &(c1, c2)), same) in out.iter_mut().zip(&ctx.hand_cards[p]).zip(&ctx.same[p]) {
            let mut mass = total - card[c1 as usize] - card[c2 as usize];
            if let Some(j) = *same {
                mass += reach_o[j] as f64;
            }
            *o = (payoff * mass) as f32;
        }
    }

    /// Showdown values with exact card removal: prefix sums of the opponent
    /// reach over strength order, and over each card's own strength-ordered list,
    /// give the weaker/stronger opponent mass that does not conflict with a hand.
    #[allow(clippy::too_many_arguments)]
        $(#[$attr])*
    pub(crate) fn showdown_cfv(table: &ShowdownTable, p: usize, reach_o: &[f32], win: f32, lose: f32, tie: f32, out: &mut [f32]) {
        let sd = &table.side[p];

        SD_BUF.with(|cell| showdown_inner(sd, &mut cell.borrow_mut(), reach_o, win, lose, tie, out))
    }


        $(#[$attr])*
    fn showdown_inner(sd: &ShowdownSide, buf: &mut [f64], reach_o: &[f32], win: f32, lose: f32, tie: f32, out: &mut [f32]) {
        let (pre, pc) = buf.split_at_mut(MAX_HANDS + 1);
        pre[0] = 0.0;
        let mut acc = 0f64;
        for (k, &j) in sd.opp.iter().enumerate() {
            acc += reach_o[j as usize] as f64;
            pre[k + 1] = acc;
        }
        let total = acc;

        let mut card_total = [0f64; 52];
        for c in 0..52 {
            let (s, e) = (sd.list_start[c] as usize, sd.list_start[c + 1] as usize);
            let base = s + c;
            pc[base] = 0.0;
            let mut acc = 0f64;
            for (k, &j) in sd.lists[s..e].iter().enumerate() {
                acc += reach_o[j as usize] as f64;
                pc[base + k + 1] = acc;
            }
            card_total[c] = acc;
        }

        let (win, lose, tie) = (win as f64, lose as f64, tie as f64);
        out.fill(0.0);
        for q in &sd.queries {
            let (a, b) = (q.c1 as usize, q.c2 as usize);
            let (ca, cb) = (card_total[a], card_total[b]);
            let w = pre[q.lo as usize] - pc[q.c1_lo as usize] - pc[q.c2_lo as usize];
            let l = (total - pre[q.hi as usize]) - (ca - pc[q.c1_hi as usize]) - (cb - pc[q.c2_hi as usize]);
            let mut nonconf = total - ca - cb;
            if q.same != u32::MAX {
                nonconf += reach_o[q.same as usize] as f64;
            }
            let t = (nonconf - w - l).max(0.0);
            out[q.hand as usize] = (w * win + l * lose + t * tie) as f32;
        }
    }


        }
    };
}

engine!(generic,);
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
engine!(avx2, #[target_feature(enable = "avx2")]);

#[inline]
fn use_avx2() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

/// One CFR pass for player `p`; see `generic::cfr`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cfr(
    ctx: &Ctx,
    node: &mut Node,
    p: usize,
    reach_p: &[f32],
    reach_o: &[f32],
    d: &Disc,
    out: &mut [f32],
    scr: &mut [f32],
) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    if use_avx2() {
        // SAFETY: AVX2 support was just checked.
        return unsafe { avx2::cfr(ctx, node, p, reach_p, reach_o, d, out, scr) };
    }
    generic::cfr(ctx, node, p, reach_p, reach_o, d, out, scr)
}

/// Best-response / average-strategy values; see `generic::evaluate`.
pub(crate) fn evaluate(
    ctx: &Ctx,
    node: &Node,
    p: usize,
    reach_o: &[f32],
    best_response: bool,
    out: &mut [f32],
    scr: &mut [f32],
) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    if use_avx2() {
        // SAFETY: AVX2 support was just checked.
        return unsafe { avx2::evaluate(ctx, node, p, reach_o, best_response, out, scr) };
    }
    generic::evaluate(ctx, node, p, reach_o, best_response, out, scr)
}

pub(crate) use generic::{average_strategy, fold_cfv};

thread_local! {
    /// f64 workspace for [`showdown_cfv`]: prefix sums by strength, then
    /// per-card prefix sums (avoids zero-filling ~30 KB of stack per call).
    static SD_BUF: RefCell<Vec<f64>> = RefCell::new(vec![0f64; 3 * MAX_HANDS + 64]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Solver, SolverConfig};
    use ps_core::evaluate as hand_strength;

    fn river_solver() -> Solver {
        let cfg = SolverConfig::from_toml(
            r#"
            board = "Ks 7d 2c 9h 3s"
            oop_range = "22-JJ,A2s-AQs,K2s-KQs,98s,T9s,AJo-AQo,KJo+"
            ip_range = "22+,A2s+,K9s+,JTs,T9s,ATo+,KQo"
            starting_pot = 10
            effective_stack = 50
            [river.oop]
            bet = [50]
            [river.ip]
            bet = [50]
            "#,
        )
        .unwrap();
        Solver::new(&cfg).unwrap()
    }

    /// Deterministic pseudo-random reach vector with some zeros.
    fn reach(n: usize, seed: u64) -> Vec<f32> {
        let mut x = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let u = (x >> 40) as f32 / (1u64 << 24) as f32;
                if u < 0.15 { 0.0 } else { u }
            })
            .collect()
    }

    /// O(n^2) reference for fold and showdown values.
    fn brute(s: &Solver, p: usize, ro: &[f32], win: f32, lose: f32, tie: f32, showdown: bool) -> Vec<f32> {
        let ctx = &s.ctx;
        let board = crate::cfr::tests::board_mask(s);
        ctx.hands[p]
            .iter()
            .map(|h| {
                let mut v = 0f64;
                for (j, o) in ctx.hands[1 - p].iter().enumerate() {
                    if h.mask() & o.mask() != 0 {
                        continue;
                    }
                    let r = ro[j] as f64;
                    if !showdown {
                        v += r * win as f64;
                    } else {
                        let (a, b) = (hand_strength(board | h.mask()), hand_strength(board | o.mask()));
                        let pay = if a > b { win } else if a < b { lose } else { tie };
                        v += r * pay as f64;
                    }
                }
                v as f32
            })
            .collect()
    }

    pub(super) fn board_mask(s: &Solver) -> u64 {
        ps_core::cards_mask(&s.board)
    }

    fn close(a: &[f32], b: &[f32], what: &str) {
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert!((x - y).abs() <= 1e-4 * (1.0 + y.abs()), "{what}[{i}]: {x} vs {y}");
        }
    }

    #[test]
    fn showdown_matches_brute_force() {
        let s = river_solver();
        for p in 0..2 {
            for seed in 0..4 {
                let ro = reach(s.ctx.hands[1 - p].len(), seed);
                let want = brute(&s, p, &ro, 17.0, -7.0, 5.0, true);
                let mut got = vec![0f32; s.ctx.hands[p].len()];
                generic::showdown_cfv(&s.ctx.tables[0], p, &ro, 17.0, -7.0, 5.0, &mut got);
                close(&got, &want, "generic");
                #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
                if use_avx2() {
                    let mut got2 = vec![0f32; got.len()];
                    unsafe { avx2::showdown_cfv(&s.ctx.tables[0], p, &ro, 17.0, -7.0, 5.0, &mut got2) };
                    assert_eq!(got, got2, "avx2 and generic differ");
                }
            }
        }
    }

    #[test]
    fn fold_matches_brute_force() {
        let s = river_solver();
        for p in 0..2 {
            let ro = reach(s.ctx.hands[1 - p].len(), 9);
            let want = brute(&s, p, &ro, 3.5, 0.0, 0.0, false);
            let mut got = vec![0f32; s.ctx.hands[p].len()];
            fold_cfv(&s.ctx, p, &ro, 3.5, &mut got);
            close(&got, &want, "fold");
        }
    }

    /// Sequential and fully parallel traversals must agree (up to float
    /// summation order), and both must solve the game.
    #[test]
    fn parallel_and_sequential_agree() {
        let cfg = SolverConfig::from_toml(
            &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/turn_srp.toml")).unwrap(),
        )
        .unwrap();
        let run = |min_work: u32| {
            PAR_MIN_WORK.store(min_work, Ordering::Relaxed);
            let mut s = Solver::new(&cfg).unwrap();
            for _ in 0..30 {
                s.iterate();
            }
            let r = (s.expected_values(), s.exploitability_pct());
            PAR_MIN_WORK.store(4096, Ordering::Relaxed);
            r
        };
        let seq = run(u32::MAX);
        let par = run(0);
        for i in 0..2 {
            assert!((seq.0[i] - par.0[i]).abs() < 5e-3, "ev {:?} vs {:?}", seq.0, par.0);
        }
        assert!((seq.1 - par.1).abs() < 0.2, "expl {} vs {}", seq.1, par.1);
    }
}
