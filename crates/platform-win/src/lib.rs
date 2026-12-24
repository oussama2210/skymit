//! Windows accessibility, input and hooks. The only crate that may use `unsafe`.
#![cfg(windows)]

mod answer;
mod approval;
mod events;
mod filter;
mod hidden;
mod inject;
mod motion;
mod overlay;
mod paint;
mod pause;
mod reader;
mod tree;
mod uia;
mod watch;
mod window;

#[cfg(test)]
mod desktop_tests;
#[cfg(test)]
mod overlay_tests;
#[cfg(test)]
mod reader_tests;

pub use approval::Declined;
pub use overlay::{Look, Overlay, OverlayError, Speed};
pub use paint::{Colour, Mood};
pub use pause::Rest;
pub use reader::{ReadError, UiReader};
pub use watch::{BeginError, HookDead, InputWatch, StartError};
