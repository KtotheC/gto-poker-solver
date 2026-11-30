use rayon::prelude::*;

use ps_core::{cards_mask, evaluate, parse_cards, Card, Hand, Range, NUM_HANDS};

use crate::cfr::{self, average_strategy, Disc};
use crate::config::SolverConfig;
use crate::tree::{self, Action, Node, TreeParams, TreeStats};

/// DCFR keeps halving negative regrets and multiplying small reach
/// probabilities, which drives values into the denormal range where x86 float
/// math is ~100x slower. Flush-to-zero + denormals-are-zero on the calling
/// thread (done lazily once per thread: the caller on entry, each rayon
/// worker the first time it takes a scratch buffer, so no per-iteration
/// broadcast latency) avoids that; the precision lost is far below
/// anything that matters to a strategy.
pub(crate) fn flush_denormals() {
    thread_local! {
        static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if DONE.with(|d| d.replace(true)) {
        return;
    }
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[allow(deprecated)]
    unsafe {
        #[cfg(target_arch = "x86")]
        use std::arch::x86::{_mm_getcsr, _mm_setcsr};
        #[cfg(target_arch = "x86_64")]
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        // FTZ (bit 15) | DAZ (bit 6)
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
}

/// One player's hand, as seen from the showdown sweep, with all the
/// board-dependent indices precomputed so evaluating a showdown is a few
/// straight-line prefix-sum lookups (no data-dependent branching).
pub(crate) struct ShowdownQuery {
    /// Index into the player's own hand list.
    pub hand: u32,
    pub c1: u8,
    pub c2: u8,
    /// Opponent hand identical to this one, or `u32::MAX`.
    pub same: u32,
    /// Number of opponent hands strictly weaker / weaker-or-equal.
    pub lo: u16,
    pub hi: u16,
    /// Positions in the per-card prefix array (see [`ShowdownSide`]) after the
    /// opponent hands holding `c1`/`c2` that are strictly weaker (`*_lo`) or
    /// weaker-or-equal (`*_hi`).
    pub c1_lo: u16,
    pub c1_hi: u16,
    pub c2_lo: u16,
    pub c2_hi: u16,
}

/// Showdown structure for one 5-card board from one player's point of view.
///
/// Opponent hands are sorted by strength. For card removal we keep, for every
/// card, the list of opponent hands containing it (also by strength); a
/// prefix sum over each list lets us subtract exactly the opponent mass that
/// conflicts with a hand. Card `c`'s prefix sums live at
/// `list_start[c] + c ..= list_start[c + 1] + c` in the prefix array (one
/// extra slot per card for the leading zero).
pub(crate) struct ShowdownSide {
    /// Opponent hand indices, ascending strength.
    pub opp: Vec<u32>,
    /// Concatenated per-card lists of opponent hand indices.
    pub lists: Vec<u32>,
    pub list_start: [u32; 53],
    /// This player's non-conflicting hands.
    pub queries: Vec<ShowdownQuery>,
}

/// Showdown data for one 5-card board; `side[p]` evaluates player `p`.
pub(crate) struct ShowdownTable {
    pub side: [ShowdownSide; 2],
}

fn build_side(
    hands: &[Vec<Hand>; 2],
    same: &[Vec<Option<usize>>; 2],
    p: usize,
    board: u64,
) -> ShowdownSide {
    let o = 1 - p;
    let strength = |h: &Hand| evaluate(board | h.mask());
    let mut opp: Vec<(u32, u32)> = hands[o]
        .iter()
        .enumerate()
        .filter(|(_, h)| h.mask() & board == 0)
        .map(|(i, h)| (strength(h), i as u32))
        .collect();
    opp.sort_unstable();
    let opp_str: Vec<u32> = opp.iter().map(|x| x.0).collect();

    let mut lists = Vec::with_capacity(2 * opp.len());
    let mut list_str: Vec<Vec<u32>> = Vec::with_capacity(52);
    let mut list_start = [0u32; 53];
    for c in 0..52u8 {
        let mut st = Vec::new();
        list_start[c as usize] = lists.len() as u32;
        for &(s, j) in &opp {
            let h = &hands[o][j as usize];
            if h.hi.0 == c || h.lo.0 == c {
                lists.push(j);
                st.push(s);
            }
        }
        list_str.push(st);
    }
    list_start[52] = lists.len() as u32;

    let base = |c: usize| list_start[c] as usize + c;
    let queries = hands[p]
        .iter()
        .enumerate()
        .filter(|(_, h)| h.mask() & board == 0)
        .map(|(i, h)| {
            let s = strength(h);
            let (c1, c2) = (h.hi.0 as usize, h.lo.0 as usize);
            let pos = |c: usize, le: bool| {
                let n = if le {
                    list_str[c].partition_point(|&x| x <= s)
                } else {
                    list_str[c].partition_point(|&x| x < s)
                };
                (base(c) + n) as u16
            };
            ShowdownQuery {
                hand: i as u32,
                c1: c1 as u8,
                c2: c2 as u8,
                same: same[p][i].map_or(u32::MAX, |j| j as u32),
                lo: opp_str.partition_point(|&x| x < s) as u16,
                hi: opp_str.partition_point(|&x| x <= s) as u16,
                c1_lo: pos(c1, false),
                c1_hi: pos(c1, true),
                c2_lo: pos(c2, false),
                c2_hi: pos(c2, true),
            }
        })
        .collect();
    ShowdownSide { opp: opp.iter().map(|x| x.1).collect(), lists, list_start, queries }
}

/// Read-only data shared by every traversal.
pub(crate) struct Ctx {
    pub hands: [Vec<Hand>; 2],
    pub hand_masks: [Vec<u64>; 2],
    pub hand_cards: [Vec<(u8, u8)>; 2],
    /// Index of the identical combo in the other player's list, if present.
    pub same: [Vec<Option<usize>>; 2],
    pub init_reach: [Vec<f32>; 2],
    pub tables: Vec<ShowdownTable>,
    pub starting_pot: f32,
    /// Scratch floats a sequential traversal of the whole tree needs.
    pub scratch_len: usize,
    pub max_hands: usize,
}

pub struct Solver {
    pub(crate) ctx: Ctx,
    pub(crate) root: Node,
    pub board: Vec<Card>,
    pub iteration: u32,
    pub stats: TreeStats,
    allocated: bool,
}

/// Strategy at one decision node.
pub struct NodeInfo {
    pub player: usize,
    pub actions: Vec<Action>,
    pub hands: Vec<Hand>,
    /// Average strategy, `[action][hand]`.
    pub strategy: Vec<f32>,
    /// The acting player's probability of reaching this node with each hand
    /// (range weight times their own earlier action frequencies).
    pub reach: Vec<f32>,
    /// Range-weighted frequency of each action.
    pub frequencies: Vec<f32>,
    /// Board including any cards dealt along the path.
    pub board: Vec<Card>,
}

impl Solver {
    /// Parse the config and build the tree (no regret storage yet; see [`Solver::allocate`]).
    pub fn new(cfg: &SolverConfig) -> Result<Solver, String> {
        let board = parse_cards(&cfg.board)?;
        if !(3..=5).contains(&board.len()) {
            return Err(format!("board must have 3-5 cards, got {}", board.len()));
        }
        if cfg.starting_pot <= 0.0 || cfg.effective_stack < 0.0 {
            return Err("starting_pot must be > 0 and effective_stack >= 0".into());
        }
        let board_mask = cards_mask(&board);
        let ranges = [Range::parse(&cfg.oop_range)?, Range::parse(&cfg.ip_range)?];

        let all = Hand::all();
        let mut hands: [Vec<Hand>; 2] = [Vec::new(), Vec::new()];
        let mut init_reach: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
        for p in 0..2 {
            for (i, h) in all.iter().enumerate() {
                let w = ranges[p].weights[i];
                if w > 0.0 && h.mask() & board_mask == 0 {
                    hands[p].push(*h);
                    init_reach[p].push(w);
                }
            }
            if hands[p].is_empty() {
                let who = if p == 0 { "OOP" } else { "IP" };
                return Err(format!("{who} range is empty after removing board cards"));
            }
        }

        let mut pos = [vec![usize::MAX; NUM_HANDS], vec![usize::MAX; NUM_HANDS]];
        for p in 0..2 {
            for (i, h) in hands[p].iter().enumerate() {
                pos[p][h.index()] = i;
            }
        }
        let same: [Vec<Option<usize>>; 2] = std::array::from_fn(|p| {
            hands[p]
                .iter()
                .map(|h| {
                    let j = pos[1 - p][h.index()];
                    (j != usize::MAX).then_some(j)
                })
                .collect()
        });
        let hand_masks: [Vec<u64>; 2] = std::array::from_fn(|p| hands[p].iter().map(|h| h.mask()).collect());
        let hand_cards: [Vec<(u8, u8)>; 2] =
            std::array::from_fn(|p| hands[p].iter().map(|h| (h.hi.0, h.lo.0)).collect());

        let built = tree::build_tree(&TreeParams::from_config(cfg), board_mask);

        let tables: Vec<ShowdownTable> = built
            .showdown_boards
            .par_iter()
            .map(|&b| ShowdownTable { side: std::array::from_fn(|p| build_side(&hands, &same, p, b)) })
            .collect();

        let mut stats = TreeStats::default();
        tree::stats(&built.root, [hands[0].len(), hands[1].len()], &mut stats);

        let max_hands = hands[0].len().max(hands[1].len());
        let scratch_len = cfr::scratch_need(&built.root, max_hands) + 4 * max_hands;

        Ok(Solver {
            ctx: Ctx {
                hands,
                hand_masks,
                hand_cards,
                same,
                init_reach,
                tables,
                starting_pot: cfg.starting_pot,
                scratch_len,
                max_hands,
            },
            root: built.root,
            board,
            iteration: 0,
            stats,
            allocated: false,
        })
    }

    pub fn hands(&self, player: usize) -> &[Hand] {
        &self.ctx.hands[player]
    }

    pub fn starting_pot(&self) -> f32 {
        self.ctx.starting_pot
    }

    /// Bytes needed for regrets and strategy sums.
    pub fn memory_bytes(&self) -> usize {
        self.stats.storage_floats * std::mem::size_of::<f32>()
    }

    pub fn allocate(&mut self) {
        if !self.allocated {
            let n = [self.ctx.hands[0].len(), self.ctx.hands[1].len()];
            tree::allocate(&mut self.root, n);
            self.allocated = true;
        }
    }

    /// Run one DCFR iteration (an update for each player).
    pub fn iterate(&mut self) {
        self.allocate();
        flush_denormals();
        self.iteration += 1;
        let d = Disc::new(self.iteration);
        let mut scratch = vec![0f32; self.ctx.scratch_len];
        let mut out = vec![0f32; self.ctx.max_hands];
        for p in 0..2 {
            let (rp, ro) = (&self.ctx.init_reach[p], &self.ctx.init_reach[1 - p]);
            cfr::cfr(&self.ctx, &mut self.root, p, rp, ro, &d, &mut out, &mut scratch);
        }
    }

    /// Total weight of non-conflicting (OOP hand, IP hand) pairs.
    fn pair_norm(&self) -> f64 {
        let mut v = vec![0f32; self.ctx.hands[0].len()];
        cfr::fold_cfv(&self.ctx, 0, &self.ctx.init_reach[1], 1.0, &mut v);
        v.iter().zip(&self.ctx.init_reach[0]).map(|(&x, &r)| x as f64 * r as f64).sum()
    }

    fn root_value(&self, p: usize, best_response: bool) -> f64 {
        flush_denormals();
        let mut scratch = vec![0f32; self.ctx.scratch_len];
        let mut v = vec![0f32; self.ctx.hands[p].len()];
        cfr::evaluate(&self.ctx, &self.root, p, &self.ctx.init_reach[1 - p], best_response, &mut v, &mut scratch);
        v.iter().zip(&self.ctx.init_reach[p]).map(|(&x, &r)| x as f64 * r as f64).sum::<f64>()
            / self.pair_norm()
    }

    /// Expected value for each player of the average strategies, in chips
    /// (they sum to the starting pot).
    pub fn expected_values(&self) -> [f32; 2] {
        assert!(self.allocated, "solve before asking for values");
        [self.root_value(0, false) as f32, self.root_value(1, false) as f32]
    }

    /// Mean best-response gain over both players, in chips:
    /// `(BR(OOP) + BR(IP) - pot) / 2`. Zero at an exact equilibrium.
    pub fn exploitability(&self) -> f32 {
        assert!(self.allocated, "solve before asking for exploitability");
        let br0 = self.root_value(0, true);
        let br1 = self.root_value(1, true);
        ((br0 + br1 - self.ctx.starting_pot as f64) / 2.0) as f32
    }

    pub fn exploitability_pct(&self) -> f32 {
        self.exploitability() / self.ctx.starting_pot * 100.0
    }

    /// Walk from the root by child index (action index at decision nodes,
    /// card index at chance nodes) and describe the decision node reached.
    pub fn node_info(&self, path: &[usize]) -> Result<NodeInfo, String> {
        let mut reach = self.ctx.init_reach.clone();
        let mut board = self.board.clone();
        let mut node = &self.root;
        for &i in path {
            match node {
                Node::Action(a) => {
                    if i >= a.children.len() {
                        return Err(format!("action index {i} out of range"));
                    }
                    let q = a.player;
                    let n = self.ctx.hands[q].len();
                    let s = self.strategy_of(a, n);
                    for h in 0..n {
                        reach[q][h] *= s[i * n + h];
                    }
                    node = &a.children[i];
                }
                Node::Chance(c) => {
                    if i >= c.children.len() {
                        return Err(format!("card index {i} out of range"));
                    }
                    let m = c.cards[i].mask();
                    for p in 0..2 {
                        for (r, &hm) in reach[p].iter_mut().zip(&self.ctx.hand_masks[p]) {
                            if hm & m != 0 {
                                *r = 0.0;
                            }
                        }
                    }
                    board.push(c.cards[i]);
                    node = &c.children[i];
                }
                Node::Terminal(_) => return Err("path runs past a terminal node".into()),
            }
        }
        match node {
            Node::Action(a) => {
                let q = a.player;
                let n = self.ctx.hands[q].len();
                let strategy = self.strategy_of(a, n);
                let total: f32 = reach[q].iter().sum();
                let frequencies = (0..a.actions.len())
                    .map(|i| {
                        let s: f32 = (0..n).map(|h| reach[q][h] * strategy[i * n + h]).sum();
                        if total > 0.0 { s / total } else { 0.0 }
                    })
                    .collect();
                Ok(NodeInfo {
                    player: q,
                    actions: a.actions.clone(),
                    hands: self.ctx.hands[q].clone(),
                    strategy,
                    reach: reach[q].clone(),
                    frequencies,
                    board,
                })
            }
            Node::Chance(c) => Err(format!(
                "path ends at a chance node; next element picks one of {} cards",
                c.cards.len()
            )),
            Node::Terminal(_) => Err("path ends at a terminal node".into()),
        }
    }

    /// Cards dealt at the chance node reached by `path`, if it is one.
    pub fn chance_cards(&self, path: &[usize]) -> Option<Vec<Card>> {
        let mut node = &self.root;
        for &i in path {
            node = match node {
                Node::Action(a) => a.children.get(i)?,
                Node::Chance(c) => c.children.get(i)?,
                Node::Terminal(_) => return None,
            };
        }
        match node {
            Node::Chance(c) => Some(c.cards.clone()),
            _ => None,
        }
    }

    fn strategy_of(&self, a: &tree::ActionNode, n: usize) -> Vec<f32> {
        if a.strat_sum.is_empty() {
            vec![1.0 / a.actions.len() as f32; a.actions.len() * n]
        } else {
            average_strategy(a, n)
        }
    }
}
