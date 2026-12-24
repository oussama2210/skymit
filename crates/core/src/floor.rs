//! The fixed floor of safety rules. No setting and no classifier can weaken it.
//!
//! Only deleting asks first. What is refused never asks.

use std::time::Duration;

use crate::{
    Action, Apps, Assessment, Beat, Element, Integrity, Key, KeyCombo, Open, Play, Proposal, Risk,
    Role, Spot, UiSnapshot,
};

const MOST_POINTS: usize = 200;
const MOST_KEYS: usize = 4;
const MOST_BEATS: usize = 60;
const LONGEST_PLAY: Duration = Duration::from_secs(10);
const LONGEST_WATCH: Duration = Duration::from_secs(60);
const FARTHEST_TURN: i32 = 5_000;
const LONGEST_SCRIPT: usize = 20_000;

const fn normal() -> Assessment {
    Assessment::new(Risk::Normal, "ordinary action")
}

const fn confirm(reason: &'static str) -> Assessment {
    Assessment::new(Risk::Confirm, reason)
}

const fn refuse(reason: &'static str) -> Assessment {
    Assessment::new(Risk::Refuse, reason)
}

/// Applies the floor and finds the element the action would reach.
pub(crate) fn assess<'a>(
    proposal: &Proposal,
    snapshot: &'a UiSnapshot,
    allowed_apps: &Apps,
) -> (Assessment, Option<&'a Element>) {
    if proposal.snapshot != snapshot.id {
        return (refuse("based on an old view of the screen"), None);
    }
    if !allowed_apps.has(&snapshot.window.app) {
        return (refuse("this app is not on your list"), None);
    }
    if snapshot.window.integrity != Integrity::Normal {
        return (refuse("this window runs as administrator"), None);
    }

    let target = match &proposal.action {
        Action::ClickElement { id, .. }
        | Action::SetText { id, .. }
        | Action::Hover { id }
        // Where it lands decides what a drag does.
        | Action::Drag { onto: id, .. }
        | Action::Scroll { at: Some(id), .. } => {
            let found = snapshot.elements.iter().find(|e| e.id == *id);
            if found.is_none() {
                return (refuse("the target does not exist"), None);
            }
            found
        }
        Action::TypeText { .. } | Action::Press(_) => snapshot.focused(),
        // The executor looks again what is really there, right before it acts.
        Action::ClickAt { spot, .. } => snapshot.at(spot.point),
        Action::HoverAt { point } => snapshot.at(*point),
        Action::Play(play) | Action::React { reply: play, .. } => match &play.at {
            Some(spot) => snapshot.at(spot.point),
            None => snapshot.focused().filter(|_| play.uses_keys()),
        },
        Action::Stroke { path, .. } => {
            // Marking the text of a password field would be the first step to
            // copying it.
            let start = path.first().and_then(|start| snapshot.at(*start));
            if start.is_some_and(|e| e.state.is_password) {
                return (target_rule(start), start);
            }
            path.last().and_then(|end| snapshot.at(*end))
        }
        Action::Scroll { at: None, .. } | Action::RunScript(_) | Action::Open(_) => None,
    };

    if let Action::Drag { id, .. } = &proposal.action
        && !snapshot.elements.iter().any(|e| e.id == *id)
    {
        return (refuse("the target does not exist"), None);
    }

    let assessment = target_rule(target)
        .stricter(label_rule(&proposal.action, target))
        .stricter(action_rule(&proposal.action));
    (assessment, target)
}

fn target_rule(target: Option<&Element>) -> Assessment {
    if target.is_some_and(|e| e.state.is_password) {
        refuse("this is a password field, and password data is not allowed")
    } else {
        // With an unknown focus, the executor looks for a password field again
        // just before it types.
        normal()
    }
}

/// Windows knows nothing about a button that is only drawn, as in a game, and
/// little about an icon without a name. Then the AI must say what it is, so that the word rules can judge it.
fn label_rule(action: &Action, target: Option<&Element>) -> Assessment {
    let spot: Option<&Spot> = match action {
        Action::ClickAt { spot, .. } => Some(spot),
        Action::Play(play) | Action::React { reply: play, .. } => play.at.as_ref(),
        _ => None,
    };
    let is_known = target.is_some_and(|e| match e.role {
        Role::Other => false,
        Role::Edit | Role::Document => true,
        _ => !e.name.expose().trim().is_empty(),
    });
    let has_label = |spot: &Spot| {
        let label = spot.label.as_ref().map_or("", |label| label.expose());
        !label.trim().is_empty()
    };
    if is_known || spot.is_none_or(has_label) {
        normal()
    } else {
        refuse("say what is at this place, as in: click at 300,200 = Play")
    }
}

fn play_rule(play: &Play) -> Assessment {
    let is_fine = |beat: &Beat| {
        beat.keys.len() <= MOST_KEYS
            && !beat.time.is_zero()
            && beat.turn.0.abs() <= FARTHEST_TURN
            && beat.turn.1.abs() <= FARTHEST_TURN
    };
    let time: Duration = play
        .beats
        .iter()
        .fold(Duration::ZERO, |sum, beat| sum.saturating_add(beat.time));
    if play.beats.is_empty() || play.beats.len() > MOST_BEATS || !play.beats.iter().all(is_fine) {
        return refuse("use 1 to 60 beats, with at most 4 keys each");
    }
    if time > LONGEST_PLAY {
        return refuse("play at most 10 seconds at a time");
    }
    if play.at.is_some() {
        // Keys go to the focus, which is not the place that was judged. And
        // nobody would know where a turned mouse lets go.
        if play.uses_keys() || play.beats.iter().any(|beat| beat.turn != (0, 0)) {
            return refuse("at a place, use only the mouse buttons");
        }
        if !play.uses_mouse() {
            return refuse("say which mouse button, such as left-mouse");
        }
    }
    play.beats
        .iter()
        .flat_map(|beat| &beat.keys)
        .map(|key| only_key_rule(*key))
        .fold(normal(), Assessment::stricter)
}

fn action_rule(action: &Action) -> Assessment {
    match action {
        Action::ClickElement { .. }
        | Action::SetText { .. }
        | Action::Hover { .. }
        | Action::Drag { .. }
        | Action::ClickAt { .. }
        | Action::HoverAt { .. } => normal(),
        Action::Stroke { path, .. } if (2..=MOST_POINTS).contains(&path.len()) => normal(),
        Action::Stroke { .. } => refuse("a line needs 2 to 200 points"),
        Action::Play(play) => play_rule(play),
        Action::React {
            area, reply, time, ..
        } => {
            if area.width == 0 || area.height == 0 {
                refuse("the area to watch is empty")
            } else if time.is_zero() || *time > LONGEST_WATCH {
                refuse("react for at most 60 seconds")
            } else {
                play_rule(reply)
            }
        }
        Action::TypeText { text } => typing_rule(text.expose()),
        Action::Press(combo) => key_rule(*combo),
        Action::RunScript(code) => script_rule(code.expose()),
        Action::Open(what) => open_rule(what),
        Action::Scroll { steps: 1..=20, .. } => normal(),
        Action::Scroll { .. } => refuse("scroll 1 to 20 steps at a time"),
    }
}

/// Opening reads nothing. Whether the agent may look at the app and use it is
/// decided at the next step, by the list of allowed apps.
pub(crate) fn open_rule(what: &Open) -> Assessment {
    match what {
        Open::App(_) | Open::Web(_) | Open::Chat(..) => normal(),
    }
}

fn typing_rule(text: &str) -> Assessment {
    // A tab can move the focus, so the rest could land in a password field.
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r'))
    {
        refuse("the text contains control characters")
    } else {
        normal()
    }
}

fn script_rule(code: &str) -> Assessment {
    if code.trim().is_empty() {
        refuse("the script is empty")
    } else if code.chars().count() > LONGEST_SCRIPT {
        refuse("the script is too long, so do it in several parts")
    } else if code
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        refuse("the script contains control characters")
    } else {
        normal()
    }
}

fn key_rule(combo: KeyCombo) -> Assessment {
    only_key_rule(combo.key)
}

fn only_key_rule(key: Key) -> Assessment {
    match key {
        Key::Char(c) if c.is_control() => refuse("the key is a control character"),
        Key::Delete => confirm("this may delete something"),
        _ => normal(),
    }
}
