//! Opens the window of `skymitt-ui`, and does what the user chooses there.
//!
//! The window is only for the start. The work runs as `skymitt talk`, a program of
//! its own, so the window can close and only the cloud and the pointer stay.

use std::error::Error;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use serde_json::{Value, json};
use skymitt_core::PrivateText;
use skymitt_platform_win::{
    Sign, codex_program, leave_own_console, let_in_front, open_page, show_error,
};
use skymitt_ui::{Ai, Choices, Host, Key, Link, Order, Saved};

use crate::listen::{self, Service};

/// Nobody needs a terminal window. The number is `CREATE_NO_WINDOW` of Windows.
const NO_TERMINAL: u32 = 0x0800_0000;
/// How long the cloud may take to appear. Reading the list of apps can be slow.
const START_LIMIT: Duration = Duration::from_secs(30);
/// How long a task may take to stop.
const STOP_LIMIT: Duration = Duration::from_secs(10);
const GLANCE: Duration = Duration::from_millis(50);

/// `skymitt` without a command.
pub fn run() -> ExitCode {
    leave_own_console();
    let _sign = Sign::Window.show();
    match skymitt_ui::run(Arc::new(Program)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            show_error(&why.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Opens it from the cloud, for the next task.
pub fn open() -> Result<(), Box<dyn Error>> {
    let window = program(&[])?.stdin(Stdio::null()).spawn()?;
    let_in_front(window.id());
    Ok(())
}

/// This program again, without a terminal.
fn program(arguments: &[&str]) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(arguments)
        .creation_flags(NO_TERMINAL)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}

struct Program;

impl Host for Program {
    fn choices(&self) -> Choices {
        // Without the file, the window asks again.
        let load = || Some(read(&fs::read_to_string(file().ok()?).ok()?));
        load().unwrap_or_default()
    }

    fn keep(&self, choices: &Choices) -> Result<(), String> {
        let save = || {
            let file = file()?;
            if let Some(folder) = file.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(file, write(choices))?;
            Ok::<_, Box<dyn Error>>(())
        };
        save().map_err(|why| format!("I could not save your choice: {why}."))
    }

    fn has_key(&self, key: Key) -> bool {
        listen::key(service(key)).is_ok()
    }

    fn save_key(&self, key: Key, words: &str) -> Result<Saved, String> {
        match listen::check_and_save(service(key), &PrivateText::new(words)) {
            Ok(true) => Ok(Saved::Works),
            Ok(false) => Ok(Saved::Unchecked),
            Err(why) => Err(why.to_string()),
        }
    }

    fn forget_key(&self, key: Key) -> Result<(), String> {
        listen::forget_key(service(key)).map_err(|why| why.to_string())
    }

    fn has_codex(&self) -> bool {
        codex_program().is_some()
    }

    fn is_running(&self) -> bool {
        Sign::Talk.is_shown()
    }

    fn start(&self, choices: &Choices, order: Order) -> Result<(), String> {
        if self.is_running() {
            return Err("Skymitt is running already.".to_owned());
        }
        let begin = || -> io::Result<Child> {
            let mut child = program(&arguments(choices, &order))?
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            if let (Some(mut input), Order::Type(words)) = (child.stdin.take(), &order) {
                input.write_all(words.as_bytes())?;
            }
            Ok(child)
        };
        let child = begin().map_err(|why| format!("I could not start: {why}."))?;
        wait_for_the_cloud(child, || Sign::Ready.is_shown(), START_LIMIT)
    }

    fn stop(&self) -> Result<(), String> {
        let _sign = Sign::Leave.show();
        let end = Instant::now() + STOP_LIMIT;
        while self.is_running() {
            if Instant::now() > end {
                return Err(
                    "It is still there. Press Ctrl+C while it works, or try again.".to_owned(),
                );
            }
            thread::sleep(GLANCE);
        }
        Ok(())
    }

    fn open(&self, link: Link) {
        open_page(link.address());
    }
}

/// What it says if it ends before the cloud is there.
fn wait_for_the_cloud(
    mut child: Child,
    is_ready: impl Fn() -> bool,
    limit: Duration,
) -> Result<(), String> {
    let end = Instant::now() + limit;
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            let mut why = String::new();
            if let Some(mut words) = child.stderr.take() {
                // Without them, the sentence below has to do.
                let _ = words.read_to_string(&mut why);
            }
            let why = why.trim().trim_start_matches("error: ");
            return Err(match why {
                "" => "It ended at once, and did not say why.".to_owned(),
                why => format!("I could not start: {why}."),
            });
        }
        if is_ready() {
            return Ok(());
        }
        if Instant::now() > end {
            // It would otherwise appear when nobody expects it.
            let _ = child.kill();
            return Err("The cloud did not appear. Please try again.".to_owned());
        }
        thread::sleep(GLANCE);
    }
}

fn arguments(choices: &Choices, order: &Order) -> Vec<&'static str> {
    let mut all = vec!["talk", "--with"];
    all.push(match choices.ai {
        Some(Ai::Codex) => "codex",
        Some(Ai::Gemini) | None => "gemini",
    });
    if choices.is_hands_free {
        all.push("--hands-free");
    }
    if !choices.speaks {
        all.push("--no-voice");
    }
    if matches!(order, Order::Type(_)) {
        all.push("--typed");
    }
    all
}

fn service(key: Key) -> Service {
    match key {
        Key::Gemini => Service::Gemini,
        Key::Deepgram => Service::Deepgram,
        Key::ElevenLabs => Service::ElevenLabs,
    }
}

/// Never holds a key.
fn file() -> Result<PathBuf, &'static str> {
    Ok(crate::settings_folder()?.join("settings.json"))
}

/// Something that is missing or wrong counts as not chosen yet.
fn read(text: &str) -> Choices {
    let usual = Choices::default();
    let Ok(all) = serde_json::from_str::<Value>(text) else {
        return usual;
    };
    let is = |name: &str, usual| all[name].as_bool().unwrap_or(usual);
    Choices {
        ai: match all["ai"].as_str() {
            Some("gemini") => Some(Ai::Gemini),
            Some("codex") => Some(Ai::Codex),
            _ => None,
        },
        is_hands_free: is("hands_free", usual.is_hands_free),
        speaks: is("speaks", usual.speaks),
    }
}

fn write(choices: &Choices) -> String {
    let ai = choices.ai.map(|ai| match ai {
        Ai::Gemini => "gemini",
        Ai::Codex => "codex",
    });
    json!({ "ai": ai, "hands_free": choices.is_hands_free, "speaks": choices.speaks }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back_as_they_were() {
        for ai in [None, Some(Ai::Gemini), Some(Ai::Codex)] {
            for is_hands_free in [false, true] {
                let choices = Choices {
                    ai,
                    is_hands_free,
                    speaks: !is_hands_free,
                };
                assert_eq!(read(&write(&choices)), choices);
            }
        }
    }

    #[test]
    fn a_damaged_file_never_opens_the_microphone() {
        for text in ["", "{", "[]", "{\"hands_free\": \"yes\", \"ai\": 3}"] {
            assert_eq!(read(text), Choices::default(), "{text}");
        }
    }

    #[test]
    fn the_talk_understands_every_choice() {
        use clap::{Args as _, FromArgMatches as _};

        for ai in [Ai::Gemini, Ai::Codex] {
            for is_hands_free in [false, true] {
                for speaks in [false, true] {
                    for order in [Order::Talk, Order::Type("a secret plan".to_owned())] {
                        let choices = Choices {
                            ai: Some(ai),
                            is_hands_free,
                            speaks,
                        };
                        let arguments = arguments(&choices, &order);
                        // Every program can read the arguments of another one.
                        assert!(!arguments.contains(&"a secret plan"));
                        let command = crate::talk::Args::augment_args(clap::Command::new("talk"));
                        let found = command.try_get_matches_from(arguments).expect("arguments");
                        crate::talk::Args::from_arg_matches(&found).expect("arguments");
                    }
                }
            }
        }
    }

    #[test]
    fn the_window_says_why_there_is_no_cloud() {
        let child = |script: &str| {
            Command::new("cmd")
                .args(["/C", script])
                .creation_flags(NO_TERMINAL)
                .stderr(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .expect("a program")
        };
        let limit = Duration::from_secs(20);
        let end = wait_for_the_cloud(child("echo error: no microphone 1>&2"), || false, limit);
        assert_eq!(end, Err("I could not start: no microphone.".to_owned()));
        let end = wait_for_the_cloud(child("exit 0"), || false, limit);
        assert!(end.is_err());
        let wait = "ping -n 5 127.0.0.1 >nul";
        assert_eq!(wait_for_the_cloud(child(wait), || true, limit), Ok(()));
        // One that hangs does not stay.
        assert!(wait_for_the_cloud(child(wait), || false, Duration::ZERO).is_err());
    }
}
