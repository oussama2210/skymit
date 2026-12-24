//! The only crate that may use the network.
//!
//! Decides what to do next and drives the agent step by step.
//!
//! The steps come from a [`Script`]. The user writes it, an AI program sends it, or
//! a [`Mind`] says it line by line: [`Codex`] or [`Live`].

mod agent;
mod codex;
mod hear;
mod key;
mod live;
mod marks;
mod message;
mod mind;
mod moves;
mod script;
mod seek;
mod socket;
mod speak;

pub use agent::{Acted, End, Happened, Limits, Next, No, Planner, Slip, Step, World, drive};
pub use codex::{Codex, CodexError, Settings};
pub use hear::{Deepgram, Ears, HearError, Patience};
pub use key::{KeyCheck, KeyOf, check_key};
pub use live::{LIVE_PLACES, Live, LiveError};
pub use marks::draw;
pub use message::Message;
pub use mind::{Mind, MindError, Said, Used, VOICE_RATE};
pub use script::{ALL_CHECKED, BadStep, Script};
pub use seek::{Seek, Seeking};
pub use speak::{ElevenLabs, SpeakError};
