use skymitt_core::{
    Action, Click, Detail, Direction, Key, KeyCombo, Open, PendingApproval, PrivateText, Prompt,
};

use crate::{Language, question};

/// Everything that the approval box shows. It comes from the action that Rust
/// will perform, not from what the model said about it.
pub fn prompt(pending: &PendingApproval, language: Language) -> Prompt {
    let pick = |english, french| match language {
        Language::English => english,
        Language::French => french,
    };
    let target = || {
        let name = pending.target().map_or("", |e| e.name.expose());
        if name.trim().is_empty() {
            pick("something without a name", "un élément sans nom").to_owned()
        } else {
            format!("“{}”", one_line(name))
        }
    };
    let mut rows = Vec::new();
    let mut label = None;
    let mut text = None;
    match pending.action() {
        Action::ClickElement { click, .. } | Action::ClickAt { click, .. } => {
            if let Action::ClickAt { spot, .. } = pending.action() {
                label = spot.label.as_ref();
            }
            let name = match click {
                Click::Single => pick("Click", "Clic"),
                Click::Double => pick("Double click", "Double clic"),
                Click::Right => pick("Right click", "Clic droit"),
            };
            rows.push((name, target()));
        }
        Action::SetText { text: new, .. } => {
            rows.push((pick("Write into", "Écrire dans"), target()));
            text = Some(new);
        }
        Action::TypeText { text: new } => {
            rows.push((pick("Type into", "Taper dans"), target()));
            text = Some(new);
        }
        Action::Press(combo) => rows.push((pick("Press", "Appuyer sur"), keys(*combo))),
        Action::Play(play) | Action::React { reply: play, .. } => {
            if let Some(spot) = &play.at {
                label = spot.label.as_ref();
                rows.push((pick("Click", "Clic"), target()));
            }
            let mut names: Vec<_> = play
                .beats
                .iter()
                .flat_map(|beat| {
                    beat.keys.iter().map(|key| {
                        keys(KeyCombo {
                            modifiers: beat.modifiers,
                            key: *key,
                        })
                    })
                })
                .collect();
            names.sort();
            names.dedup();
            if !names.is_empty() {
                rows.push((pick("Press", "Appuyer sur"), names.join(" ")));
            }
            if matches!(pending.action(), Action::React { once: false, .. }) {
                let often = pick("maybe several times", "peut-être plusieurs fois");
                rows.push((pick("How often", "Combien"), often.to_owned()));
            }
        }
        Action::Hover { .. } | Action::HoverAt { .. } => {
            rows.push((pick("Point at", "Pointer sur"), target()))
        }
        Action::Drag { .. } | Action::Stroke { .. } => {
            if let Action::Stroke { label: said, .. } = pending.action() {
                label = said.as_ref();
            }
            let moved = pending.moved().map_or("", |e| e.name.expose());
            rows.push((pick("Drag", "Glisser"), format!("“{}”", one_line(moved))));
            rows.push((pick("Onto", "Sur"), target()));
        }
        Action::Scroll { direction, .. } => {
            let way = match direction {
                Direction::Up => pick("up", "vers le haut"),
                Direction::Down => pick("down", "vers le bas"),
                Direction::Left => pick("left", "vers la gauche"),
                Direction::Right => pick("right", "vers la droite"),
            };
            rows.push((pick("Scroll", "Faire défiler"), way.to_owned()));
            if pending.target().is_some() {
                rows.push((pick("Over", "Sur"), target()));
            }
        }
        Action::RunScript(code) => {
            let what = pick("a script", "un script");
            rows.push((pick("Run", "Exécuter"), what.to_owned()));
            text = Some(code);
        }
        Action::Open(what) => {
            let what = match what {
                Open::App(app) => format!("“{}”", one_line(&app.name)),
                Open::Web(address) => one_line(address.expose()),
                Open::Chat(app, _) => one_line(&app.name),
            };
            rows.push((pick("Open", "Ouvrir"), what));
        }
    }
    if let Some(label) = label {
        let said = format!("“{}”", one_line(label.expose()));
        rows.push((pick("The AI sees", "L’IA voit"), said));
    }
    if let Some(window) = pending.window() {
        rows.push((pick("App", "Application"), one_line(window.app.as_str())));
        rows.push((pick("Window", "Fenêtre"), one_line(window.title.expose())));
    }
    // Last, because it may have many lines.
    if let Some(text) = text {
        rows.push((pick("Text", "Texte"), lines(text.expose())));
    }
    Prompt {
        question: question(pending, language),
        details: rows
            .into_iter()
            .map(|(name, value)| Detail {
                name,
                value: PrivateText::new(value),
            })
            .collect(),
        yes: pick("Yes, do it", "Oui, vas-y"),
        no: pick("No", "Non"),
        more: pick("Show the rest", "Voir la suite"),
        hint: pick(
            "Yes: Ctrl+Shift+Y   No: Esc",
            "Oui : Ctrl+Maj+Y   Non : Échap",
        ),
    }
}

/// Marks each end of a line, so that typed text cannot pass for one of our own
/// rows.
fn lines(text: &str) -> String {
    let lines: Vec<_> = text.lines().map(one_line).collect();
    let mut all = lines.join(" ↵\n");
    if text.ends_with('\n') {
        all.push_str(" ↵");
    }
    all
}

fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\t' | '\n' | '\r' => ' ',
            c if is_deceptive(c) => '\u{FFFD}',
            c => c,
        })
        .collect()
}

/// Characters that are invisible or change the order of the letters. They can
/// make a file or a recipient look like another one.
fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{AD}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{180E}' | '\u{3164}'
            | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

fn keys(combo: KeyCombo) -> String {
    let m = combo.modifiers;
    let held = [
        (m.ctrl, "Ctrl+"),
        (m.alt, "Alt+"),
        (m.shift, "Shift+"),
        (m.win, "Windows+"),
    ];
    let mut keys: String = held
        .iter()
        .filter_map(|(is_held, name)| is_held.then_some(*name))
        .collect();
    match combo.key {
        Key::Char(c) => keys.push_str(&one_line(&c.to_string()).to_uppercase()),
        Key::Function(number) => keys.push_str(&format!("F{number}")),
        // The names of all other keys are safe to show and to log.
        key => keys.push_str(&format!("{key:?}")),
    }
    keys
}
