//! The skymitt command line program.

mod apps;
mod ask;
mod cursor;
mod desk;
mod snapshot;
mod steps;
mod windows_list;

use std::error::Error;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Real-time computer-use agent for Windows.
#[derive(Parser)]
#[command(name = "skymitt", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Shows what the agent would see in an app. Sends nothing anywhere.
    Snapshot(snapshot::Args),
    /// Shows or changes the list of apps that the agent may use.
    Apps(apps::Args),
    /// Shows an approval question to try it out. Nothing is performed.
    Ask(ask::Args),
    /// Performs steps that you write. Uses no AI model.
    Do(steps::Args),
    /// Lists the open windows that the agent could switch to.
    Windows,
    /// Plays a demo of the agent's cursor. Clicks and types nothing.
    Cursor(cursor::Args),
}

/// Where the choices of the user are kept. Keys are never there.
fn settings_folder() -> Result<PathBuf, &'static str> {
    let folder = std::env::var_os("APPDATA").ok_or("Windows did not say where settings belong")?;
    Ok(Path::new(&folder).join("skymitt"))
}

fn main() -> ExitCode {
    let result: Result<(), Box<dyn Error>> = match Cli::parse().command {
        Command::Snapshot(args) => snapshot::run(&args).map_err(Into::into),
        Command::Apps(args) => apps::run(&args),
        Command::Ask(args) => ask::run(&args),
        Command::Do(args) => steps::run(&args),
        Command::Cursor(args) => cursor::run(&args),
        Command::Windows => windows_list::run(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Whoever started it may not listen any more.
            let _ = writeln!(io::stderr(), "error: {error}");
            ExitCode::FAILURE
        }
    }
}
