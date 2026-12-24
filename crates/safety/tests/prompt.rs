//! What the approval box says about an action.

use std::time::Instant;

use skymitt_core::*;
use skymitt_safety::*;

struct AlwaysAsk;

impl RiskClassifier for AlwaysAsk {
    fn classify(&self, _: &Action, _: Option<&Element>, _: Option<&WindowInfo>) -> Assessment {
        Assessment::new(Risk::Confirm, "a test")
    }
}

fn ask(action: Action, name: &str, title: &str) -> PendingApproval {
    let target = Element {
        id: ElementId(1),
        role: Role::Button,
        name: PrivateText::new(name),
        bounds: ScreenRect {
            left: 0,
            top: 0,
            width: 10,
            height: 10,
        },
        state: ElementState {
            enabled: true,
            focused: true,
            is_password: false,
            on: None,
        },
    };
    let app = AppId::new("cmd.exe");
    let snapshot = UiSnapshot {
        id: SnapshotId(1),
        taken_at: Instant::now(),
        window: WindowInfo {
            app: app.clone(),
            title: PrivateText::new(title),
            integrity: Integrity::Normal,
        },
        elements: vec![target],
        truncated: false,
    };
    let run = StopToken::new().begin_run().expect("idle");
    let gate = Gate::new(run, vec![app], AlwaysAsk);
    let proposal = Proposal {
        snapshot: snapshot.id,
        action,
    };
    let state = ResponseState::Complete;
    match gate.review(proposal, &snapshot, state, Instant::now()) {
        Verdict::NeedsApproval(pending) => pending,
        other => panic!("expected a question, got {other:?}"),
    }
}

fn click() -> Action {
    Action::ClickElement {
        id: ElementId(1),
        click: Click::Single,
    }
}

fn type_text(text: &str) -> Action {
    Action::TypeText {
        text: PrivateText::new(text),
    }
}

fn rows(prompt: &Prompt) -> Vec<(&str, &str)> {
    let row = |d: &'static str, v| (d, v);
    prompt
        .details
        .iter()
        .map(|d| row(d.name, d.value.expose()))
        .collect()
}

#[test]
fn it_names_the_real_target_app_and_window() {
    let prompt = prompt(&ask(click(), "Delete", "Old files"), Language::English);
    assert_eq!(prompt.question, "This may delete something. Are you sure?");
    let expected = [
        ("Click", "“Delete”"),
        ("App", "cmd.exe"),
        ("Window", "Old files"),
    ];
    assert_eq!(rows(&prompt), expected);
}

#[test]
fn it_shows_the_whole_text_and_speaks_french() {
    let long = "abc ".repeat(3000);
    let prompt = prompt(&ask(type_text(&long), "Console", "x"), Language::French);
    let rows = rows(&prompt);
    assert_eq!(rows[0], ("Taper dans", "“Console”"));
    assert_eq!(*rows.last().expect("rows"), ("Texte", long.as_str()));
    assert_eq!((prompt.yes, prompt.no), ("Oui, vas-y", "Non"));
}

#[test]
fn keys_are_spelled_out() {
    let press = |key, shift| {
        Action::Press(KeyCombo {
            modifiers: Modifiers {
                ctrl: true,
                shift,
                ..Modifiers::default()
            },
            key,
        })
    };
    for (action, name) in [
        (press(Key::Enter, false), "Ctrl+Enter"),
        (press(Key::Char('w'), true), "Ctrl+Shift+W"),
        (press(Key::Function(4), false), "Ctrl+F4"),
    ] {
        let prompt = prompt(&ask(action, "Console", "x"), Language::English);
        assert_eq!(rows(&prompt)[0], ("Press", name));
    }
}

#[test]
fn names_and_text_cannot_pretend_to_be_our_own_words() {
    // A name with a line of its own, and one with reversed letters.
    let name = "Delete\nApp:  safe.exe \u{202E}cod.exe\u{200B}";
    let text = "dir\nApp:  safe.exe\n";
    let shown = prompt(&ask(click(), name, name), Language::English);
    for (_, value) in rows(&shown) {
        assert!(!value.contains(['\n', '\u{202E}', '\u{200B}']), "{value:?}");
    }
    assert!(rows(&shown)[0].1.contains('\u{FFFD}'), "it stays visible");
    let shown = prompt(&ask(type_text(text), "Console", "x"), Language::English);
    let last = *rows(&shown).last().expect("rows");
    assert_eq!(last, ("Text", "dir ↵\nApp:  safe.exe ↵"));
}

#[test]
fn a_target_without_a_name_is_called_that() {
    let prompt = prompt(&ask(click(), " ", "x"), Language::English);
    assert_eq!(rows(&prompt)[0], ("Click", "something without a name"));
}
