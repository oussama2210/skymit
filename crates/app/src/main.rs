//! The skymitt command line program.

mod ahead;
mod apps;
mod ask;
mod blank;
mod cursor;
mod desk;
mod feed;
mod listen;
mod mcp;
mod overhear;
mod run;
mod say;
mod session;
mod snapshot;
mod steps;
mod talk;
mod window;
mod windows_list;

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Real-time computer-use agent for Windows. Without a command, its window opens.
#[derive(Parser)]
#[command(name = "skymitt", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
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
    /// Does a task that you describe, with the Codex app and your ChatGPT plan,
    /// or with Gemini Live and your Gemini key.
    Run(run::Args),
    /// Lets an AI program such as Claude Code or Codex use the computer. It
    /// starts this command itself.
    Mcp,
    /// Saves your key for Deepgram, which hears you for Codex, for ElevenLabs,
    /// which speaks for Codex, or for Gemini.
    SetKey {
        /// deepgram, elevenlabs or gemini. Without it, deepgram.
        // Plain words, because an error of clap would show a key that somebody
        // wrote here.
        #[arg(value_name = "SERVICE")]
        words: Vec<OsString>,
    },
    /// Tries the microphone: shows one sentence that you say.
    Listen,
    /// Click the cloud and speak: Codex or Gemini does what you say. With --to,
    /// your words are typed into an AI app instead.
    Talk(talk::Args),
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
    let Some(command) = Cli::parse().command else {
        return window::run();
    };
    let result: Result<(), Box<dyn Error>> = match command {
        Command::Snapshot(args) => snapshot::run(&args).map_err(Into::into),
        Command::Apps(args) => apps::run(&args),
        Command::Ask(args) => ask::run(&args),
        Command::Do(args) => steps::run(&args),
        Command::Cursor(args) => cursor::run(&args),
        Command::Run(args) => run::run(&args),
        Command::Mcp => mcp::run(),
        Command::SetKey { words } => listen::save_key(&words),
        Command::Listen => listen::run(),
        Command::Talk(args) => talk::run(&args),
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
