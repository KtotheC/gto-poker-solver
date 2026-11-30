//! Core poker primitives: cards, two-card hands (combos), a 5–7 card hand
//! evaluator and a range parser.

pub mod card;
pub mod eval;
pub mod range;

pub use card::{cards_mask, class_name, parse_card, parse_cards, Card, Hand, NUM_HANDS};
pub use eval::{category, evaluate, Category, Strength};
pub use range::Range;
