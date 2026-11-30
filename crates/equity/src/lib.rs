//! Equity calculation, suit isomorphism and preflop equity tables.

pub mod calc;
pub mod iso;
pub mod preflop;
mod rng;

pub use calc::{equity, parse_player, EquityConfig, EquityResult, Player};
pub use preflop::PreflopTable;
