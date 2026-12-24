//! Windows accessibility, input and hooks. The only crate that may use `unsafe`.
#![cfg(windows)]

mod act;
mod answer;
mod approval;
mod apps;
mod check;
mod clipboard;
mod events;
mod executor;
mod filter;
mod hidden;
mod inject;
mod microphone;
mod motion;
mod overlay;
mod paint;
mod pause;
mod picture;
mod play;
mod reader;
mod script;
mod secret;
mod shell;
mod sign;
mod speaker;
mod tree;
mod uia;
mod voice;
mod watch;
mod window;

#[cfg(test)]
mod desktop_tests;
#[cfg(test)]
mod executor_tests;
#[cfg(test)]
mod overlay_tests;
#[cfg(test)]
mod reader_tests;

pub use approval::Declined;
pub use apps::{NoList, Opened, app_of_link, codex_program, installed_apps, open_windows};
pub use check::Check;
pub use executor::{ActError, Executor, Problem};
pub use microphone::{Microphone, MicrophoneError, Noticed, SAMPLE_RATE, SoundSource};
pub use overlay::{Look, Overlay, OverlayError, Speed};
pub use paint::{Colour, Mood};
pub use pause::Rest;
pub use picture::{Part, Picture};
pub use reader::{ReadError, UiReader};
pub use script::takes_scripts;
pub use secret::{delete_secret, load_secret, read_hidden_line, save_secret};
pub use shell::{leave_own_console, let_in_front, open_page, show_error};
pub use sign::{Shown, Sign};
pub use speaker::Speaker;
pub use watch::{BeginError, HookDead, InputWatch, StartError};
