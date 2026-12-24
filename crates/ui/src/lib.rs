//! The window of Skymitt: which AI does the work, the keys, and a start button.
//! It closes when the work begins. Then only the cloud and the pointer are there.
//!
//! Nothing here knows Windows, files or the network. Whoever opens the window
//! gives it a [`Host`] that does all of that.

mod look;
mod pages;
mod parts;
mod state;

use std::sync::Arc;

use eframe::egui::{self, ViewportBuilder};

pub use state::{Ai, Choices, Key, Link, Order, Saved};

/// What the window needs from the program. All of it may be called from any
/// thread. The errors are shown to the user.
pub trait Host: Send + Sync + 'static {
    fn choices(&self) -> Choices;
    fn keep(&self, choices: &Choices) -> Result<(), String>;
    fn has_key(&self, key: Key) -> bool;
    /// Asks the service whether the key works, and saves it if it is not wrong.
    /// May take some seconds.
    fn save_key(&self, key: Key, words: &str) -> Result<Saved, String>;
    fn forget_key(&self, key: Key) -> Result<(), String>;
    /// Whether the Codex app is installed.
    fn has_codex(&self) -> bool;
    /// Whether the cloud is on the screen.
    fn is_running(&self) -> bool;
    /// Comes back when the cloud is on the screen.
    fn start(&self, choices: &Choices, order: Order) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
    fn open(&self, link: Link);
}

#[derive(Debug)]
pub struct Failed(String);

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the window cannot be shown ({}). Everything also works in a terminal: skymitt --help",
            self.0
        )
    }
}

impl std::error::Error for Failed {}

/// Shows the window until it is closed. Only on the main thread.
pub fn run(host: Arc<dyn Host>) -> Result<(), Failed> {
    let icon = include_bytes!("../../../docs/brand/skymitt-icon-256.png");
    let viewport = ViewportBuilder::default()
        .with_title("Skymitt")
        .with_app_id("skymitt")
        .with_inner_size([900.0, 600.0])
        .with_min_inner_size([760.0, 560.0]);
    let options = eframe::NativeOptions {
        viewport: match eframe::icon_data::from_png_bytes(icon) {
            Ok(icon) => viewport.with_icon(icon),
            Err(_) => viewport,
        },
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    let fonts = look::fonts().map_err(Failed)?;
    eframe::run_native(
        "skymitt",
        options,
        Box::new(move |window| {
            look::apply(&window.egui_ctx, fonts);
            Ok(Box::new(pages::Window::new(host)))
        }),
    )
    .map_err(|why| Failed(why.to_string()))
}

impl eframe::App for pages::Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
}
