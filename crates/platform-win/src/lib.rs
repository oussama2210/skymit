//! Windows accessibility, input and hooks. The only crate that may use `unsafe`.
#![cfg(windows)]

mod events;
mod filter;
mod inject;
mod pause;
mod reader;
mod tree;
mod uia;
mod watch;
mod window;

#[cfg(test)]
mod desktop_tests;
#[cfg(test)]
mod reader_tests;

pub use pause::Rest;
pub use reader::{ReadError, UiReader};
pub use watch::{BeginError, HookDead, InputWatch, StartError};
