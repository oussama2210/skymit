//! The only crate that may use the network.
//!
//! Decides what to do next and drives the agent step by step.
//!
//! The steps come from a [`Script`]. The user writes it, an AI program sends it, or
//! an AI model says it line by line.

mod agent;
mod marks;
mod message;
mod moves;
mod script;
mod seek;

pub use agent::{Acted, End, Happened, Limits, Next, No, Planner, Slip, Step, World, drive};
pub use marks::draw;
pub use message::Message;
pub use script::{ALL_CHECKED, BadStep, Script};
pub use seek::{Seek, Seeking};
