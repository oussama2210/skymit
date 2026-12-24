//! `skymitt do`: performs steps that the user writes. Everything is connected
//! here as it will be with a model: reading, gate, question, cursor, input and
//! check.

use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_brain::{End, Limits, No, Script, drive};
use skymitt_core::{AppId, Apps, Scope, UiTree};
use skymitt_platform_win::{Mood, Overlay, ReadError, UiReader, installed_apps};
use skymitt_safety::Language;

use crate::apps;
use crate::desk::{CLIPBOARD_NOTICE, Desk, not_listed};

/// How long the user has to bring the app in front.
const FRONT_LIMIT: Duration = Duration::from_secs(60);
/// Time to let go of the mouse, because moving it stops the task.
const HANDS_OFF: Duration = Duration::from_millis(1500);

#[derive(clap::Args)]
#[command(after_help = "\
Steps, each in quotes:
  open chrome            go amazon.com
  click File             double-click Report      right-click Report
  write Search = news    type hello               press ctrl+s
  scroll down            scroll up 5 in Results   press playpause
  scroll to History      wait for Finished        wait 3
  hover Products         drag Report onto Archive press alt+left
  script app.documents.length   JavaScript inside Photoshop, Illustrator,
                         InDesign or After Effects, if it is in front

Add what you expect, so that the step can be checked:
  click File -> see Save as     also: title <text>, gone, on, off

Examples:
  skymitt do \"open notepad\" \"click File -> see Save as\" \"press esc\"
  skymitt do notepad.exe \"click File\"     begins in an app that is open")]
pub struct Args {
    /// What to do, in order. The first one may be an app that is open already,
    /// such as notepad.exe.
    #[arg(required = true)]
    steps: Vec<String>,
    /// Begins at once, without waiting for the app to be in front. Typing and
    /// keys need the app in front.
    #[arg(long)]
    now: bool,
    /// Asks in French.
    #[arg(long)]
    french: bool,
}

pub fn run(args: &Args) -> Result<(), Box<dyn Error>> {
    let (app, steps) = match args.steps.split_first() {
        Some((first, rest)) if is_program(first) => (Some(AppId::new(first)), rest),
        _ => (None, &args.steps[..]),
    };
    let mut script = Script::parse(steps, &installed_apps()?)?;
    let allowed = apps::allowed()?;
    if let Some(app) = app.as_ref().filter(|app| !allowed.has(app)) {
        return Err(not_listed(app).into());
    }

    let scope = app.clone().map_or(Scope::Active, Scope::App);
    let mut desk = Desk::open(scope, allowed, |line| println!("{line}"))?;
    if args.french {
        desk.language = Language::French;
    }
    if let Some(app) = app.as_ref().filter(|_| !args.now) {
        desk.overlay.show(Mood::Waiting, "Click on the app");
        println!(
            "Click on the window of {}. Then let go of the mouse.",
            app.as_str()
        );
        wait_until_in_front(&desk.reader, app, &desk.is_stopped)?;
        desk.overlay.show(Mood::Ready, "Starting");
        thread::sleep(HANDS_OFF);
    }
    println!("Ctrl+C stops the agent. So does moving the mouse or pressing a key.");
    println!("{CLIPBOARD_NOTICE}");

    let mut gate = desk.begin()?;
    let end = drive(&mut gate, &mut script, &mut desk, Limits::default());
    // The task is over, so the user may move again.
    drop(gate);
    desk.watch.release_all();
    for words in &desk.answers {
        println!("{words}");
    }
    tell(&desk.overlay, &end);
    match end {
        End::Done(_) => Ok(()),
        End::GaveUp(why) => Err(why.into()),
        End::No(no) => Err(in_words(no).into()),
    }
}

fn is_program(text: &str) -> bool {
    !text.contains(' ') && text.to_lowercase().ends_with(".exe")
}

fn wait_until_in_front(
    reader: &UiReader,
    app: &AppId,
    is_stopped: &AtomicBool,
) -> Result<(), Box<dyn Error>> {
    let until = Instant::now() + FRONT_LIMIT;
    loop {
        match reader.snapshot(Scope::Active, &Apps::Only(vec![app.clone()])) {
            Ok(_) => return Ok(()),
            Err(error @ ReadError::Elevated) => return Err(error.into()),
            Err(_) if is_stopped.load(Ordering::SeqCst) => return Err("stopped".into()),
            Err(_) if Instant::now() > until => return Err("the app was not in front".into()),
            Err(_) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

pub fn in_words(no: No) -> &'static str {
    match no {
        No::Declined => "The user was asked if this may be deleted, and said no, so I stopped.",
        No::NoAnswer => {
            "This looks like deleting, so the user was asked on the screen. There was no answer, so I stopped."
        }
        No::Stopped => "Stopped",
    }
}

/// Says how it ended, for long enough to read it.
fn tell(overlay: &Overlay, end: &End) {
    let (mood, words) = match end {
        End::Done(words) => (Mood::Speaking, words.as_str()),
        End::GaveUp(why) => (Mood::Speaking, why.as_str()),
        End::No(No::Stopped) => (Mood::Stopped, "Stopped"),
        End::No(no) => (Mood::Speaking, in_words(*no)),
    };
    if matches!(end, End::Done(_)) {
        println!("{words}");
    }
    overlay.show(mood, words);
    thread::sleep(Duration::from_secs(3));
}
