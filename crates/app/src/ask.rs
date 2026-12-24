//! `skymitt ask`: shows an approval question to try it out. The action behind
//! it is made up and is never performed.

use std::error::Error;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{
    Action, AppId, Element, ElementId, ElementState, Gate, Integrity, PrivateText, Proposal,
    ResponseState, Role, ScreenRect, SnapshotId, UiSnapshot, Verdict, WindowInfo,
};
use skymitt_platform_win::{Declined, InputWatch, Look, Mood, Overlay};
use skymitt_safety::{Language, WordRules, prompt};

#[derive(clap::Args)]
pub struct Args {
    /// Asks in French.
    #[arg(long)]
    french: bool,
    /// Uses a long text, which needs more than one page.
    #[arg(long)]
    long: bool,
}

pub fn run(args: &Args) -> Result<(), Box<dyn Error>> {
    println!("This is a demo. Nothing is deleted, whatever you answer.");
    let watch = Arc::new(InputWatch::start()?);
    let stopper = watch.clone();
    let overlay = Overlay::start(Look::default(), move || stopper.stop())?;
    let gate = Gate::new(watch.begin_run()?, vec![AppId::new("demo.exe")], WordRules);

    let language = if args.french {
        Language::French
    } else {
        Language::English
    };
    let snapshot = made_up_window();
    let proposal = Proposal {
        snapshot: snapshot.id,
        action: Action::SetText {
            id: ElementId(1),
            text: PrivateText::new(text(args)),
        },
    };
    let state = ResponseState::Complete;
    let Verdict::NeedsApproval(pending) = gate.review(proposal, &snapshot, state, Instant::now())
    else {
        return Err("the demo action did not need a question".into());
    };
    let words = prompt(&pending, language);
    let pick = |english, french| if args.french { french } else { english };
    let (mood, answer) = match overlay.ask(&watch, pending, words) {
        // The permission is dropped here without being used.
        Ok(_unused) => (
            Mood::Speaking,
            pick(
                "You said yes. This was a demo, so nothing happened.",
                "Tu as dit oui. C'était une démo, rien ne s'est passé.",
            ),
        ),
        Err(Declined::No) => (Mood::Speaking, pick("You said no.", "Tu as dit non.")),
        Err(Declined::NoAnswer) => (
            Mood::Speaking,
            pick(
                "There was no answer in time. That means no.",
                "Pas de réponse à temps. Cela veut dire non.",
            ),
        ),
        Err(Declined::Stopped) => (Mood::Stopped, pick("Stopped", "Arrêté")),
    };
    println!("{answer}");
    overlay.show(mood, answer);
    thread::sleep(Duration::from_secs(4));
    Ok(())
}

fn text(args: &Args) -> String {
    let one = "del C:\\Demo\\old-report.txt\n";
    one.repeat(if args.long { 28 } else { 1 })
}

/// A terminal, where a command that deletes needs a question.
fn made_up_window() -> UiSnapshot {
    UiSnapshot {
        id: SnapshotId(1),
        taken_at: Instant::now(),
        window: WindowInfo {
            app: AppId::new("demo.exe"),
            title: PrivateText::new("Command Prompt"),
            integrity: Integrity::Normal,
        },
        elements: vec![Element {
            id: ElementId(1),
            role: Role::Edit,
            name: PrivateText::new("Terminal"),
            bounds: ScreenRect {
                left: 0,
                top: 0,
                width: 100,
                height: 20,
            },
            state: ElementState {
                enabled: true,
                focused: true,
                is_password: false,
                on: None,
            },
        }],
        truncated: false,
    }
}
