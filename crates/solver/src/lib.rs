//! Heads-up postflop solver.
//!
//! The game tree is built from a [`SolverConfig`] (board, both ranges, pot,
//! stacks and a bet-size menu per street and player) and solved with
//! Discounted CFR (alpha = 1.5, beta = 0, gamma = 2), vectorised over every
//! hand in each player's range. Card removal is handled exactly at chance
//! nodes and at showdowns, which use an O(n) sorted sweep.
//!
//! Player 0 is out of position (OOP), player 1 is in position (IP).

mod cfr;
pub mod config;
pub mod solver;
pub mod tree;

pub use config::{SolverConfig, StreetConfig, StreetSizes};
pub use solver::{NodeInfo, Solver};
pub use tree::{Action, Node};

pub const OOP: usize = 0;
pub const IP: usize = 1;
