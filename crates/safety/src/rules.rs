use skymitt_core::{
    Action, Assessment, Element, Key, KeyCombo, Open, PendingApproval, Play, PrivateText, Risk,
    RiskClassifier, Role, UiSnapshot, WindowInfo,
};

use crate::code;
use crate::kind::{Kind, Language, question_for};
use crate::secrets::shows_secret;
use crate::words;

const TERMINALS: &[&str] = &[
    "alacritty.exe",
    "bash.exe",
    "cmd.exe",
    "conhost.exe",
    "mintty.exe",
    "openconsole.exe",
    "powershell.exe",
    "powershell_ise.exe",
    "pwsh.exe",
    "wezterm-gui.exe",
    "windowsterminal.exe",
    "wsl.exe",
];

/// Asks before deleting, in English and French. Nothing else asks. Password and bank card fields are refused.
///
/// The rules read names, so a delete button without a name or with a misleading
/// one can still get past them.
#[derive(Debug, Clone, Copy, Default)]
pub struct WordRules;

impl RiskClassifier for WordRules {
    fn classify(
        &self,
        action: &Action,
        target: Option<&Element>,
        window: Option<&WindowInfo>,
    ) -> Assessment {
        kind(action, target, window).map_or(
            Assessment::new(Risk::Normal, "nothing here deletes"),
            Kind::assessment,
        )
    }
}

/// The question to show and to say aloud. The exact target and text belong on
/// the screen, next to it.
pub fn question(pending: &PendingApproval, language: Language) -> &'static str {
    let kind = kind(pending.action(), pending.target(), pending.window());
    question_for(kind, language)
}

fn kind(action: &Action, target: Option<&Element>, window: Option<&WindowInfo>) -> Option<Kind> {
    let name = target.map_or("", |e| e.name.expose());
    let role = target.map(|e| e.role);
    // Outside a text field, "#" deletes the open email in Gmail.
    let in_text_field = matches!(role, Some(Role::Edit | Role::Document | Role::ComboBox));
    match action {
        Action::ClickElement { .. } => click_kind(role, name, None),
        Action::ClickAt { spot, .. } => click_kind(role, name, spot.label.as_ref()),
        Action::Play(Play { at: Some(spot), .. })
        | Action::React {
            reply: Play { at: Some(spot), .. },
            ..
        } => click_kind(role, name, spot.label.as_ref()),
        Action::SetText { text, .. } => typing_kind(name, window, text.expose()),
        Action::TypeText { text } => {
            let is_shortcut = !in_text_field && text.expose().contains('#');
            typing_kind(name, window, text.expose()).or(is_shortcut.then_some(Kind::Delete))
        }
        Action::Press(combo) => key_kind(*combo, name, in_text_field, window),
        Action::Play(play) | Action::React { reply: play, .. } => {
            let combos = play.beats.iter().flat_map(|beat| {
                beat.keys.iter().map(|key| KeyCombo {
                    modifiers: beat.modifiers,
                    key: *key,
                })
            });
            let kinds = combos.filter_map(|combo| key_kind(combo, name, in_text_field, window));
            // Refusing wins over asking.
            kinds.max_by_key(|kind| *kind == Kind::Secret)
        }
        Action::RunScript(script) => code::kind(script.expose()),
        // The Start menu also lists programs such as "Uninstall ...".
        Action::Open(Open::App(app)) => words::deletes(&app.name).then_some(Kind::Delete),
        // The target of a drag is where it lands.
        Action::Drag { .. } => words::is_bin(name).then_some(Kind::Delete),
        Action::Stroke { label, .. } => {
            let label = label.as_ref().map_or("", PrivateText::expose);
            (words::is_bin(name) || words::is_bin(label)).then_some(Kind::Delete)
        }
        Action::Open(Open::Web(_) | Open::Chat(..))
        | Action::Scroll { .. }
        | Action::Hover { .. }
        | Action::HoverAt { .. } => None,
    }
}

/// `label` is what the AI says about it. It can only add a question.
fn click_kind(role: Option<Role>, name: &str, label: Option<&PrivateText>) -> Option<Kind> {
    // Clicking a text field only puts the cursor in it.
    let is_text = matches!(role, Some(Role::Edit | Role::Document));
    let label = label.map_or("", PrivateText::expose);
    ((!is_text && words::deletes(name)) || words::is_bin(label)).then_some(Kind::Delete)
}

fn key_kind(
    combo: KeyCombo,
    name: &str,
    in_text_field: bool,
    window: Option<&WindowInfo>,
) -> Option<Kind> {
    // Moving to the next field is the right way out of a secret field.
    if types_text(combo) && words::is_secret_field(name) {
        return Some(Kind::Secret);
    }
    let deletes = match combo.key {
        Key::Delete => true,
        Key::Char('#') => !in_text_field,
        // Explorer moves the selected files to the recycle bin.
        Key::Char('d' | 'D') => {
            combo.modifiers.ctrl && window.is_some_and(|w| w.app.as_str() == "explorer.exe")
        }
        _ => false,
    };
    deletes.then_some(Kind::Delete)
}

/// Whether a picture of the screen must not show this field, because it is for a
/// password or a bank card.
pub fn is_secret(element: &Element) -> bool {
    let is_field = matches!(element.role, Role::Edit | Role::Document | Role::ComboBox);
    element.state.is_password || (is_field && words::is_secret_field(element.name.expose()))
}

/// Whether a window looks as if it shows bank or password data. Then an AI gets
/// nothing of it before it asks. Only a guess from words, so it can be wrong in
/// both directions.
pub fn may_be_private(seen: &UiSnapshot) -> bool {
    words::is_private_title(seen.window.title.expose())
        || seen.elements.iter().any(|element| {
            let name = element.name.expose();
            is_secret(element) || shows_secret(name) || words::is_bank_data(name)
        })
}

fn typing_kind(name: &str, window: Option<&WindowInfo>, text: &str) -> Option<Kind> {
    if words::is_secret_field(name) {
        Some(Kind::Secret)
    } else if window.is_some_and(|w| is_command_field(name, w)) && words::command_deletes(text) {
        Some(Kind::Delete)
    } else {
        None
    }
}

/// Ctrl+V would paste into the field, so Ctrl does not make a key harmless.
fn types_text(combo: KeyCombo) -> bool {
    matches!(combo.key, Key::Char(_) | Key::Space)
}

/// A terminal, a terminal panel inside an editor, or the Windows Run dialog.
fn is_command_field(name: &str, window: &WindowInfo) -> bool {
    let app = window.app.as_str();
    let is_run_dialog = app == "explorer.exe"
        && (words::is_any(window.title.expose(), &["run", "executer"])
            || words::is_any(name, &["open", "ouvrir"]));
    TERMINALS.contains(&app) || is_run_dialog || words::is_terminal_field(name)
}
