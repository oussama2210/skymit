//! Risk rules, word lists, and the questions that ask for approval.
//!
//! These rules come on top of the fixed floor in `core`. They can make the gate
//! stricter but never weaker.

mod answer;
mod code;
mod kind;
mod prompt;
mod rules;
mod secrets;
mod words;

pub use answer::{Answer, is_goodbye, is_stop, spoken_answer};
pub use kind::Language;
pub use prompt::prompt;
pub use rules::{WordRules, is_secret, may_be_private, question};
pub use secrets::shows_secret;
