#![allow(dead_code, reason = "each test file uses a different part")]

use std::time::Instant;

use skymitt_core::*;

pub const APP: &str = "notepad.exe";

/// Adds nothing, so the result shows the fixed floor alone.
pub struct Permissive;

impl RiskClassifier for Permissive {
    fn classify(&self, _: &Action, _: Option<&Element>, _: Option<&WindowInfo>) -> Assessment {
        Assessment::new(Risk::Low, "permissive")
    }
}

pub struct Always(pub Risk);

impl RiskClassifier for Always {
    fn classify(&self, _: &Action, _: Option<&Element>, _: Option<&WindowInfo>) -> Assessment {
        Assessment::new(self.0, "always")
    }
}

pub fn element(id: u32, role: Role, name: &str) -> Element {
    Element {
        id: ElementId(id),
        role,
        name: PrivateText::new(name),
        bounds: ScreenRect {
            left: -10,
            top: 0,
            width: 20,
            height: 20,
        },
        state: ElementState {
            enabled: true,
            focused: false,
            is_password: false,
            on: None,
        },
    }
}

pub fn focused(mut e: Element) -> Element {
    e.state.focused = true;
    e
}

pub fn password(mut e: Element) -> Element {
    e.state.is_password = true;
    e
}

pub fn snapshot(elements: Vec<Element>) -> UiSnapshot {
    UiSnapshot {
        id: SnapshotId(1),
        taken_at: Instant::now(),
        window: WindowInfo {
            app: AppId::new(APP),
            title: PrivateText::new("Untitled"),
            integrity: Integrity::Normal,
        },
        elements,
        truncated: false,
    }
}

pub fn propose(action: Action) -> Proposal {
    Proposal {
        snapshot: SnapshotId(1),
        action,
    }
}

pub fn click(id: u32) -> Action {
    Action::ClickElement {
        id: ElementId(id),
        click: Click::Single,
    }
}

pub fn set_text(id: u32, text: &str) -> Action {
    Action::SetText {
        id: ElementId(id),
        text: PrivateText::new(text),
    }
}

pub fn type_text(text: &str) -> Action {
    Action::TypeText {
        text: PrivateText::new(text),
    }
}

/// Reads shortcuts such as `ctrl+shift+Delete`. Single letters are characters.
pub fn press(keys: &str) -> Action {
    let mut modifiers = Modifiers::default();
    let mut key = None;
    for part in keys.split('+') {
        match part {
            "ctrl" => modifiers.ctrl = true,
            "alt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "win" => modifiers.win = true,
            "Enter" => key = Some(Key::Enter),
            "Tab" => key = Some(Key::Tab),
            "Escape" => key = Some(Key::Escape),
            "Space" => key = Some(Key::Space),
            "Backspace" => key = Some(Key::Backspace),
            "Delete" => key = Some(Key::Delete),
            "Down" => key = Some(Key::Down),
            "F4" => key = Some(Key::Function(4)),
            other => key = other.chars().next().map(Key::Char),
        }
    }
    Action::Press(KeyCombo {
        modifiers,
        key: key.expect("a key"),
    })
}

pub fn gate(token: &StopToken, classifier: impl RiskClassifier + 'static) -> Gate {
    let run = token.begin_run().expect("no other run");
    Gate::new(run, vec![AppId::new(APP)], classifier)
}

pub fn review(gate: &Gate, action: Action, snapshot: &UiSnapshot) -> Verdict {
    gate.review(
        propose(action),
        snapshot,
        ResponseState::Complete,
        Instant::now(),
    )
}

pub fn risk_of(verdict: &Verdict) -> Risk {
    match verdict {
        Verdict::Allowed(_) => Risk::Normal,
        Verdict::NeedsApproval(_) | Verdict::WaitForResponse => Risk::Confirm,
        Verdict::Refused(_) => Risk::Refuse,
    }
}
