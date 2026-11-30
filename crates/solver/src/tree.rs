//! Game tree construction for heads-up postflop play.

use std::collections::HashMap;
use std::fmt;

use ps_core::Card;

use crate::config::{SolverConfig, StreetSizes};

const EPS: f32 = 1e-4;

/// Amounts are the actor's total chips committed **on this street** after the action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Fold,
    Check,
    Call,
    Bet(f32),
    Raise(f32),
    AllIn(f32),
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Action::Fold => write!(f, "Fold"),
            Action::Check => write!(f, "Check"),
            Action::Call => write!(f, "Call"),
            Action::Bet(x) => write!(f, "Bet {x:.2}"),
            Action::Raise(x) => write!(f, "Raise to {x:.2}"),
            Action::AllIn(x) => write!(f, "All-in {x:.2}"),
        }
    }
}

pub enum Node {
    Action(ActionNode),
    Chance(ChanceNode),
    Terminal(Terminal),
}

impl Node {
    /// Number of terminal nodes in this subtree.
    pub(crate) fn work(&self) -> u32 {
        match self {
            Node::Action(a) => a.work,
            Node::Chance(c) => c.work,
            Node::Terminal(_) => 1,
        }
    }
}

pub struct ActionNode {
    pub player: usize,
    pub actions: Vec<Action>,
    pub children: Vec<Node>,
    /// Cumulative regrets, laid out `[action][hand]`. Empty until allocated.
    pub regrets: Vec<f32>,
    /// Cumulative (discounted) strategy weights, `[action][hand]`.
    pub strat_sum: Vec<f32>,
    /// Number of terminal nodes below (a proxy for traversal cost; used to
    /// decide where to fork parallel tasks).
    pub work: u32,
}

pub struct ChanceNode {
    /// The card dealt to reach `children[i]`.
    pub cards: Vec<Card>,
    pub children: Vec<Node>,
    /// Cards not on the board before this deal (52 - board length).
    pub deck_left: usize,
    /// Number of terminal nodes below.
    pub work: u32,
}

pub enum Terminal {
    /// `folder` gives up the pot; they lose `folder_contrib` (chips they put in
    /// during the solved streets) and the other player wins pot + that amount.
    Fold { folder: usize, folder_contrib: f32 },
    /// Both players committed `contrib`; `table` indexes the showdown table.
    Showdown { contrib: f32, table: usize },
}

pub(crate) struct TreeParams {
    pub starting_pot: f32,
    pub effective_stack: f32,
    /// `[street][player]`
    pub sizes: [[StreetSizes; 2]; 3],
    pub max_raises: u8,
    pub allin_threshold: f32,
}

impl TreeParams {
    pub fn from_config(cfg: &SolverConfig) -> TreeParams {
        let s = |st: usize| [cfg.street(st).oop.clone(), cfg.street(st).ip.clone()];
        TreeParams {
            starting_pot: cfg.starting_pot,
            effective_stack: cfg.effective_stack,
            sizes: [s(0), s(1), s(2)],
            max_raises: cfg.max_raises,
            allin_threshold: cfg.allin_threshold,
        }
    }
}

pub(crate) struct BuiltTree {
    pub root: Node,
    /// Distinct 5-card boards that need a showdown table, indexed by `Terminal::Showdown::table`.
    pub showdown_boards: Vec<u64>,
}

pub(crate) fn build_tree(params: &TreeParams, board: u64) -> BuiltTree {
    let street = match board.count_ones() {
        3 => 0,
        4 => 1,
        5 => 2,
        n => panic!("board must have 3-5 cards, got {n}"),
    };
    let mut b = Builder { p: params, boards: Vec::new(), index: HashMap::new() };
    let root = b.build_action(St {
        street,
        board,
        base: [0.0; 2],
        bet: [0.0; 2],
        player: 0,
        raises: 0,
        last_inc: 0.0,
        acted: 0,
    });
    BuiltTree { root, showdown_boards: b.boards }
}

struct Builder<'a> {
    p: &'a TreeParams,
    boards: Vec<u64>,
    index: HashMap<u64, usize>,
}

#[derive(Clone, Copy)]
struct St {
    street: usize,
    board: u64,
    /// Chips each player committed on earlier solved streets.
    base: [f32; 2],
    /// Chips each player committed on this street.
    bet: [f32; 2],
    player: usize,
    raises: u8,
    /// Size of the last bet/raise increment (for min-raise).
    last_inc: f32,
    acted: u8,
}

impl Builder<'_> {
    fn pot(&self, s: &St) -> f32 {
        self.p.starting_pot + s.base[0] + s.base[1] + s.bet[0] + s.bet[1]
    }

    fn stack(&self, s: &St, p: usize) -> f32 {
        self.p.effective_stack - s.base[p] - s.bet[p]
    }

    fn options(&self, s: &St) -> Vec<Action> {
        let p = s.player;
        let o = 1 - p;
        let sizes = &self.p.sizes[s.street][p];
        let to_call = s.bet[o] - s.bet[p];
        let stack = self.stack(s, p);
        let pot = self.pot(s);
        let thr = self.p.allin_threshold;
        let allin_to = s.bet[p] + stack;

        let mut acts = Vec::new();
        let mut amounts: Vec<(f32, bool)> = Vec::new();
        let push_add =|add: f32, amounts: &mut Vec<(f32, bool)>| {
            if add >= stack - EPS || add >= stack * thr {
                amounts.push((allin_to, true));
            } else {
                amounts.push((s.bet[p] + add, false));
            }
        };

        if to_call > EPS {
            acts.push(Action::Fold);
            acts.push(Action::Call);
            let opp_stack = self.stack(s, o);
            if s.raises < self.p.max_raises && stack > to_call + EPS && opp_stack > EPS {
                let min_add = to_call + s.last_inc.max(EPS);
                for &pct in &sizes.raise {
                    let add = (to_call + pct / 100.0 * (pot + to_call)).max(min_add);
                    push_add(add, &mut amounts);
                }
                if sizes.allin {
                    amounts.push((allin_to, true));
                }
            }
        } else {
            acts.push(Action::Check);
            if stack > EPS {
                for &pct in &sizes.bet {
                    push_add(pct / 100.0 * pot, &mut amounts);
                }
                if sizes.allin {
                    amounts.push((allin_to, true));
                }
            }
        }

        amounts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        amounts.dedup_by(|later, kept| {
            if (later.0 - kept.0).abs() < 0.01 {
                kept.1 |= later.1;
                true
            } else {
                false
            }
        });
        for (to, allin) in amounts {
            acts.push(if allin {
                Action::AllIn(to)
            } else if to_call > EPS {
                Action::Raise(to)
            } else {
                Action::Bet(to)
            });
        }
        acts
    }

    fn build_action(&mut self, s: St) -> Node {
        let actions = self.options(&s);
        let children: Vec<Node> = actions.iter().map(|&a| self.child(&s, a)).collect();
        let work = children.iter().map(Node::work).sum();
        Node::Action(ActionNode {
            player: s.player,
            actions,
            children,
            regrets: Vec::new(),
            strat_sum: Vec::new(),
            work,
        })
    }

    fn child(&mut self, s: &St, a: Action) -> Node {
        let p = s.player;
        let o = 1 - p;
        match a {
            Action::Fold => {
                Node::Terminal(Terminal::Fold { folder: p, folder_contrib: s.base[p] + s.bet[p] })
            }
            Action::Check => {
                if s.acted == 0 {
                    let mut n = *s;
                    n.player = o;
                    n.acted = 1;
                    self.build_action(n)
                } else {
                    self.end_street(*s)
                }
            }
            Action::Call => {
                let mut n = *s;
                n.bet[p] = n.bet[o];
                self.end_street(n)
            }
            Action::Bet(to) | Action::Raise(to) | Action::AllIn(to) => {
                let facing = s.bet[o] - s.bet[p] > EPS;
                let mut n = *s;
                n.bet[p] = to;
                n.last_inc = to - s.bet[o];
                if facing {
                    n.raises += 1;
                }
                n.player = o;
                n.acted = s.acted.saturating_add(1);
                self.build_action(n)
            }
        }
    }

    fn end_street(&mut self, s: St) -> Node {
        let base = [s.base[0] + s.bet[0], s.base[1] + s.bet[1]];
        debug_assert!((base[0] - base[1]).abs() < 1e-3, "street ended with unequal contributions");
        if s.street == 2 {
            return self.showdown(s.board, base[0]);
        }
        let allin = self.p.effective_stack - base[0] <= EPS;
        self.chance(s.street + 1, s.board, base, allin)
    }

    /// Deal the card for `street` (1 = turn, 2 = river).
    fn chance(&mut self, street: usize, board: u64, base: [f32; 2], allin: bool) -> Node {
        let deck_left = 52 - board.count_ones() as usize;
        let mut cards = Vec::with_capacity(deck_left);
        let mut children = Vec::with_capacity(deck_left);
        for c in 0..52u8 {
            if board & (1u64 << c) != 0 {
                continue;
            }
            let nb = board | (1u64 << c);
            cards.push(Card(c));
            children.push(if allin {
                self.runout(street, nb, base)
            } else {
                self.build_action(St {
                    street,
                    board: nb,
                    base,
                    bet: [0.0; 2],
                    player: 0,
                    raises: 0,
                    last_inc: 0.0,
                    acted: 0,
                })
            });
        }
        let work = children.iter().map(Node::work).sum();
        Node::Chance(ChanceNode { cards, children, deck_left, work })
    }

    /// No more betting possible: deal out the remaining streets.
    fn runout(&mut self, street: usize, board: u64, base: [f32; 2]) -> Node {
        if street == 2 {
            self.showdown(board, base[0])
        } else {
            self.chance(street + 1, board, base, true)
        }
    }

    fn showdown(&mut self, board: u64, contrib: f32) -> Node {
        let next = self.boards.len();
        let table = *self.index.entry(board).or_insert(next);
        if table == next {
            self.boards.push(board);
        }
        Node::Terminal(Terminal::Showdown { contrib, table })
    }
}

/// Counts used for memory estimates and reporting.
#[derive(Default, Debug, Clone, Copy)]
pub struct TreeStats {
    pub action_nodes: usize,
    pub chance_nodes: usize,
    pub terminal_nodes: usize,
    /// Number of f32 slots needed for regrets + strategy sums.
    pub storage_floats: usize,
}

pub(crate) fn stats(node: &Node, hands: [usize; 2], acc: &mut TreeStats) {
    match node {
        Node::Action(a) => {
            acc.action_nodes += 1;
            acc.storage_floats += 2 * a.actions.len() * hands[a.player];
            for c in &a.children {
                stats(c, hands, acc);
            }
        }
        Node::Chance(c) => {
            acc.chance_nodes += 1;
            for ch in &c.children {
                stats(ch, hands, acc);
            }
        }
        Node::Terminal(_) => acc.terminal_nodes += 1,
    }
}

pub(crate) fn allocate(node: &mut Node, hands: [usize; 2]) {
    match node {
        Node::Action(a) => {
            let len = a.actions.len() * hands[a.player];
            a.regrets = vec![0.0; len];
            a.strat_sum = vec![0.0; len];
            for c in &mut a.children {
                allocate(c, hands);
            }
        }
        Node::Chance(c) => {
            for ch in &mut c.children {
                allocate(ch, hands);
            }
        }
        Node::Terminal(_) => {}
    }
}
