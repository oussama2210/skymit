//! Decides whether an action did what it should. When in doubt, it did not.

use crate::{Action, ElementState, PrivateText, UiSnapshot};

/// What should be true after an action, and was not true before.
///
/// "Something changed" is not here on purpose: a clock or an advert changes
/// too, so it would turn a click that did nothing into a success.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expected {
    /// The window has this in its title. Letter case is ignored.
    WindowTitle(PrivateText),
    /// Something with exactly this name appears. Letter case is ignored.
    Appears(PrivateText),
    /// The target disappears, such as a dialog button after a click.
    TargetGone,
    /// The box, option or tab is now on, or off.
    TargetOn(bool),
    TargetFocused,
    /// The target holds exactly this text.
    TargetText(PrivateText),
    /// This text was added to the target.
    TargetGained(PrivateText),
    /// The target held this text and does not any more, such as a message box
    /// after sending.
    TargetLost(PrivateText),
}

impl Expected {
    /// What we can expect without being told. A click can do anything, so there
    /// is nothing to check it against.
    pub fn by_default(action: &Action) -> Option<Self> {
        match action {
            Action::SetText { text, .. } => Some(Self::TargetText(text.clone())),
            Action::TypeText { text } => Some(Self::TargetGained(text.clone())),
            Action::ClickElement { .. }
            | Action::Press(_)
            | Action::Scroll { .. }
            | Action::Hover { .. }
            | Action::Drag { .. }
            | Action::ClickAt { .. }
            | Action::HoverAt { .. }
            | Action::Stroke { .. }
            | Action::Play(_)
            | Action::React { .. }
            | Action::RunScript(_)
            | Action::Open(_) => None,
        }
    }

    /// Whether this is about the element that the action was for. Otherwise it
    /// is about the whole window.
    pub fn is_about_target(&self) -> bool {
        !matches!(self, Self::WindowTitle(_) | Self::Appears(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It was not so before, and it is now.
    Confirmed,
    /// Nobody can tell. Never report this as a success.
    NotConfirmed,
    /// The screen shows that it did not work.
    Contradicted,
}

/// The element that an action was for, at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetNow {
    Present {
        state: ElementState,
        /// `None` if it has no text or it could not be read. Always `None` for
        /// a password field.
        text: Option<PrivateText>,
    },
    Gone,
    Unknown,
}

/// What was seen before or after an action. Holds only what the expectation is
/// about.
#[derive(Debug, Clone)]
pub enum Evidence {
    Window(UiSnapshot),
    Target(TargetNow),
    Missing,
}

pub fn judge(expected: &Expected, before: &Evidence, after: &Evidence) -> Outcome {
    match (before, after) {
        (Evidence::Window(before), Evidence::Window(after)) => {
            judge_window(expected, before, after)
        }
        (Evidence::Target(before), Evidence::Target(after)) => {
            judge_target(expected, before, after)
        }
        _ => Outcome::NotConfirmed,
    }
}

/// Whether waiting longer can still confirm it. Some apps never let anybody read
/// a text back.
pub fn may_still_show(expected: &Expected, before: &Evidence, after: &Evidence) -> bool {
    if !expected.is_about_target() {
        return true;
    }
    let Evidence::Target(TargetNow::Present { text, .. }) = before else {
        return false;
    };
    let compares_text = matches!(
        expected,
        Expected::TargetGained(_) | Expected::TargetLost(_)
    );
    let can_compare = text.is_some() || !compares_text;
    can_compare && !matches!(after, Evidence::Target(TargetNow::Gone))
}

/// Whether the beginning of the typed text is there and the rest may still come.
/// Text that arrived wrong is not worth waiting for.
pub fn is_arriving(expected: &Expected, before: &Evidence, after: &Evidence) -> bool {
    let text = |evidence: &Evidence| match evidence {
        Evidence::Target(TargetNow::Present { text, .. }) => text.as_ref().map(lines),
        _ => None,
    };
    let Expected::TargetGained(added) = expected else {
        return false;
    };
    let (Some(old), Some(new)) = (text(before), text(after)) else {
        return false;
    };
    let added = lines(added);
    let arrived = new.chars().count().saturating_sub(old.chars().count());
    let start: String = added.chars().take(arrived).collect();
    arrived > 0 && start.len() < added.len() && new.contains(&start)
}

fn judge_window(expected: &Expected, before: &UiSnapshot, after: &UiSnapshot) -> Outcome {
    let is_new = match expected {
        Expected::WindowTitle(part) => {
            let part = simple(part);
            let has = |s: &UiSnapshot| simple(&s.window.title).contains(&part);
            !part.is_empty() && !has(before) && has(after)
        }
        Expected::Appears(name) => {
            let name = simple(name);
            let count = |s: &UiSnapshot| {
                let is_it = |e: &&crate::Element| has_words(&simple(&e.name), &name);
                s.elements.iter().filter(is_it).count()
            };
            // If the first look was incomplete, it may have been there already.
            !name.is_empty() && !before.truncated && count(after) > count(before)
        }
        _ => false,
    };
    // It may still come, or have another name. That proves nothing.
    if is_new {
        Outcome::Confirmed
    } else {
        Outcome::NotConfirmed
    }
}

fn judge_target(expected: &Expected, before: &TargetNow, after: &TargetNow) -> Outcome {
    let TargetNow::Present {
        state: old,
        text: old_text,
    } = before
    else {
        return Outcome::NotConfirmed;
    };
    let (new, new_text) = match after {
        TargetNow::Present { state, text } => (state, text),
        TargetNow::Gone if *expected == Expected::TargetGone => return Outcome::Confirmed,
        TargetNow::Gone | TargetNow::Unknown => return Outcome::NotConfirmed,
    };
    match expected {
        Expected::TargetGone => Outcome::Contradicted,
        Expected::TargetOn(wanted) => switched(old.on, new.on, *wanted),
        Expected::TargetFocused => switched(Some(old.focused), Some(new.focused), true),
        Expected::TargetText(wanted) => match new_text {
            Some(text) if lines(text) == lines(wanted) => Outcome::Confirmed,
            Some(_) => Outcome::Contradicted,
            None => Outcome::NotConfirmed,
        },
        Expected::TargetGained(words) | Expected::TargetLost(words) => {
            let (Some(old), Some(new)) = (old_text, new_text) else {
                return Outcome::NotConfirmed;
            };
            let words = lines(words);
            let count = |text| lines(text).matches(&words).count();
            let is_lost = matches!(expected, Expected::TargetLost(_));
            let (less, more) = if is_lost { (new, old) } else { (old, new) };
            if !words.is_empty() && count(more) > count(less) {
                Outcome::Confirmed
            } else {
                Outcome::Contradicted
            }
        }
        Expected::WindowTitle(_) | Expected::Appears(_) => Outcome::NotConfirmed,
    }
}

fn switched(old: Option<bool>, new: Option<bool>, wanted: bool) -> Outcome {
    match (old, new) {
        (_, Some(new)) if new != wanted => Outcome::Contradicted,
        (Some(old), Some(_)) if old != wanted => Outcome::Confirmed,
        // It was like this before, so the action proves nothing.
        _ => Outcome::NotConfirmed,
    }
}

/// Whether these words are in the text, and not only a part of a word. Apps
/// often add something, such as "Display is 408".
fn has_words(text: &str, words: &str) -> bool {
    let is_edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    text.match_indices(words).any(|(start, found)| {
        is_edge(text[..start].chars().next_back())
            && is_edge(text[start + found.len()..].chars().next())
    })
}

fn simple(text: &PrivateText) -> String {
    text.expose().trim().to_lowercase()
}

/// Windows apps change the kind of line break.
fn lines(text: &PrivateText) -> String {
    text.expose().replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::{AppId, Element, ElementId, Integrity, Role, ScreenRect, SnapshotId, WindowInfo};
    use Outcome::{Confirmed, Contradicted, NotConfirmed};

    fn text(text: &str) -> PrivateText {
        PrivateText::new(text)
    }

    fn state(on: Option<bool>, focused: bool) -> ElementState {
        ElementState {
            enabled: true,
            focused,
            is_password: false,
            on,
        }
    }

    fn window(title: &str, names: &[&str]) -> Evidence {
        let element = |name: &&str| Element {
            id: ElementId(1),
            role: Role::Button,
            name: text(name),
            bounds: ScreenRect {
                left: 0,
                top: 0,
                width: 9,
                height: 9,
            },
            state: state(None, false),
        };
        Evidence::Window(UiSnapshot {
            id: SnapshotId(1),
            taken_at: Instant::now(),
            window: WindowInfo {
                app: AppId::new("app.exe"),
                title: text(title),
                integrity: Integrity::Normal,
            },
            elements: names.iter().map(element).collect(),
            truncated: false,
        })
    }

    fn holds(content: Option<&str>) -> Evidence {
        Evidence::Target(TargetNow::Present {
            state: state(None, false),
            text: content.map(text),
        })
    }

    fn switch(on: Option<bool>, focused: bool) -> Evidence {
        Evidence::Target(TargetNow::Present {
            state: state(on, focused),
            text: None,
        })
    }

    #[test]
    fn a_message_is_sent_only_if_the_box_held_it() {
        let lost = Expected::TargetLost(text("Hello you"));
        let full = holds(Some("Hello you\n"));
        let empty = holds(Some(""));
        assert_eq!(judge(&lost, &full, &empty), Confirmed);
        assert_eq!(judge(&lost, &full, &full), Contradicted);
        assert_eq!(judge(&lost, &empty, &empty), Contradicted);
        assert_eq!(judge(&lost, &full, &holds(None)), NotConfirmed);
        let gone = Evidence::Target(TargetNow::Gone);
        assert_eq!(judge(&lost, &full, &gone), NotConfirmed);
    }

    #[test]
    fn a_long_text_that_is_half_there_is_still_arriving() {
        let gained = Expected::TargetGained(text("hello you"));
        let arrives = |old, new| is_arriving(&gained, &holds(old), &holds(new));
        assert!(arrives(Some("a"), Some("ahel")));
        assert!(!arrives(Some("a"), Some("a")), "nothing came");
        assert!(!arrives(Some("a"), Some("aHello You")), "it was changed");
        assert!(!arrives(Some("a"), Some("ahellll")), "it came out wrong");
        assert!(!arrives(None, Some("hel")));
        let lost = Expected::TargetLost(text("hello you"));
        assert!(!is_arriving(&lost, &holds(Some("")), &holds(Some("hel"))));
    }

    #[test]
    fn words_count_only_as_whole_words() {
        assert!(has_words("l’affichage est 408", "408"));
        assert!(has_words("save as…", "save as"));
        assert!(has_words("408", "408"));
        assert!(has_words("unsaved, saved", "saved"));
        assert!(!has_words("l’affichage est 4086", "408"));
        assert!(!has_words("unsaved", "saved"));
    }

    #[test]
    fn nobody_waits_for_what_can_never_be_seen() {
        let present = |text: Option<&str>| {
            Evidence::Target(TargetNow::Present {
                state: crate::ElementState {
                    enabled: true,
                    focused: true,
                    is_password: false,
                    on: None,
                },
                text: text.map(PrivateText::new),
            })
        };
        let (gone, unknown) = (
            Evidence::Target(TargetNow::Gone),
            Evidence::Target(TargetNow::Unknown),
        );
        let gained = Expected::TargetGained(PrivateText::new("a"));
        assert!(may_still_show(
            &gained,
            &present(Some("")),
            &present(Some(""))
        ));
        assert!(may_still_show(&gained, &present(Some("")), &unknown));
        assert!(may_still_show(
            &gained,
            &present(Some("")),
            &Evidence::Missing
        ));
        assert!(!may_still_show(&gained, &present(None), &present(None)));
        assert!(!may_still_show(&gained, &present(Some("")), &gone));
        assert!(!may_still_show(&gained, &unknown, &present(Some("a"))));
        assert!(may_still_show(
            &Expected::TargetGone,
            &present(None),
            &present(None)
        ));
        let title = Expected::WindowTitle(PrivateText::new("a"));
        assert!(may_still_show(
            &title,
            &Evidence::Missing,
            &Evidence::Missing
        ));
    }

    #[test]
    fn a_new_title_or_name_confirms_but_an_old_one_does_not() {
        let title = Expected::WindowTitle(text("save as"));
        let editor = window("Notes", &["Save"]);
        let dialog = window("Save As", &["Save", "Cancel"]);
        assert_eq!(judge(&title, &editor, &dialog), Confirmed);
        assert_eq!(judge(&title, &dialog, &dialog), NotConfirmed);
        assert_eq!(judge(&title, &editor, &editor), NotConfirmed);

        let name = |name: &str| Expected::Appears(text(name));
        assert_eq!(judge(&name("cancel"), &editor, &dialog), Confirmed);
        assert_eq!(judge(&name("Save"), &editor, &dialog), NotConfirmed);
        let two = window("Save As", &["Save", "save"]);
        assert_eq!(judge(&name("Save"), &editor, &two), Confirmed);
        for empty in [name(" "), Expected::WindowTitle(text(""))] {
            assert_eq!(judge(&empty, &editor, &dialog), NotConfirmed);
        }
    }

    #[test]
    fn an_unrelated_change_confirms_nothing() {
        let before = window("12:00", &["Save"]);
        let after = window("12:01", &["Save", "Advert"]);
        let expected = Expected::Appears(text("Saved"));
        assert_eq!(judge(&expected, &before, &after), NotConfirmed);
    }

    #[test]
    fn an_incomplete_first_look_proves_nothing() {
        let Evidence::Window(mut before) = window("Page", &[]) else {
            panic!("a window");
        };
        before.truncated = true;
        let after = window("Page", &["Sent"]);
        let expected = Expected::Appears(text("Sent"));
        let before = Evidence::Window(before);
        assert_eq!(judge(&expected, &before, &after), NotConfirmed);
    }

    #[test]
    fn switches_must_really_switch() {
        let (on, off) = (switch(Some(true), false), switch(Some(false), false));
        let unknown = switch(None, false);
        let want = Expected::TargetOn(true);
        assert_eq!(judge(&want, &off, &on), Confirmed);
        assert_eq!(judge(&want, &off, &off), Contradicted);
        assert_eq!(judge(&want, &on, &on), NotConfirmed, "it did nothing");
        assert_eq!(judge(&want, &on, &off), Contradicted);
        assert_eq!(judge(&want, &unknown, &on), NotConfirmed);
        assert_eq!(judge(&want, &off, &unknown), NotConfirmed);

        let focus = Expected::TargetFocused;
        let focused = switch(None, true);
        assert_eq!(judge(&focus, &unknown, &focused), Confirmed);
        assert_eq!(judge(&focus, &focused, &focused), NotConfirmed);
        assert_eq!(judge(&focus, &unknown, &unknown), Contradicted);
    }

    #[test]
    fn text_is_compared_with_what_was_there_before() {
        let gained = Expected::TargetGained(text("a\nb"));
        let old = holds(Some("a\r\nb "));
        assert_eq!(judge(&gained, &holds(Some("")), &old), Confirmed);
        let same = judge(&gained, &old, &old);
        assert_eq!(same, Contradicted, "it was there before we typed");
        let twice = holds(Some("a\r\nb a\r\nb"));
        assert_eq!(judge(&gained, &old, &twice), Confirmed);
        assert_eq!(judge(&gained, &holds(None), &twice), NotConfirmed);
        assert_eq!(judge(&gained, &old, &holds(None)), NotConfirmed);

        let whole = Expected::TargetText(text("été"));
        assert_eq!(judge(&whole, &old, &holds(Some("été"))), Confirmed);
        assert_eq!(judge(&whole, &old, &holds(Some("ete"))), Contradicted);
    }

    #[test]
    fn only_a_target_that_was_there_can_be_gone() {
        let gone = || Evidence::Target(TargetNow::Gone);
        let unknown = || Evidence::Target(TargetNow::Unknown);
        let there = holds(None);
        let expected = Expected::TargetGone;
        assert_eq!(judge(&expected, &there, &gone()), Confirmed);
        assert_eq!(judge(&expected, &there, &there), Contradicted);
        assert_eq!(judge(&expected, &there, &unknown()), NotConfirmed);
        assert_eq!(judge(&expected, &unknown(), &gone()), NotConfirmed);
        assert_eq!(judge(&expected, &there, &Evidence::Missing), NotConfirmed);
        let on = Expected::TargetOn(true);
        assert_eq!(judge(&on, &there, &gone()), NotConfirmed);
    }

    #[test]
    fn a_click_has_no_default_expectation() {
        let click = Action::ClickElement {
            id: ElementId(1),
            click: crate::Click::Single,
        };
        assert_eq!(Expected::by_default(&click), None);
    }
}
