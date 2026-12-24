//! Windows accessibility, input and hooks. The only crate that may use `unsafe`.
#![cfg(windows)]

mod reader;
mod tree;
mod uia;
mod window;

#[cfg(test)]
mod reader_tests;

pub use reader::{ReadError, UiReader};
