//! Performs an action and looks whether it worked.

use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{
    Action, Apps, AuthorizedAction, ElementId, Evidence, Expected, InputSink, Outcome, Scope,
    SnapshotId, TargetNow, UiSnapshot, UiTree, is_arriving, judge, may_still_show,
};
use windows::Win32::UI::Accessibility::UIA_E_ELEMENTNOTAVAILABLE;

use crate::reader::Session;
use crate::{ActError, Executor};

/// How long an action may take to show its result.
const LIMIT: Duration = Duration::from_secs(2);
/// The same for a long text that has only partly arrived. The Codex app showed 23
/// of 276 letters for more than two seconds.
const LONGEST: Duration = Duration::from_secs(10);
/// And this much more for each letter.
const PER_LETTER: Duration = Duration::from_millis(20);
const PAUSE: Duration = Duration::from_millis(50);

/// What to look for after an action.
#[derive(Debug, Clone)]
pub struct Check<'a> {
    before: &'a UiSnapshot,
    target: Option<ElementId>,
    expected: Option<Expected>,
    scope: Scope,
    allowed: &'a Apps,
}

impl<'a> Check<'a> {
    /// `expected` may be left out. Then typing is checked by reading the text
    /// back, and a click is never confirmed.
    ///
    /// `scope` is where the result should appear, which can be a new window.
    pub fn new(
        action: &Action,
        before: &'a UiSnapshot,
        expected: Option<Expected>,
        scope: Scope,
        allowed: &'a Apps,
    ) -> Self {
        let target = match action {
            Action::ClickElement { id, .. }
            | Action::SetText { id, .. }
            | Action::Hover { id }
            | Action::Drag { id, .. } => Some(*id),
            Action::Scroll { at, .. } => *at,
            Action::TypeText { .. } | Action::Press(_) => before.focused().map(|e| e.id),
            Action::ClickAt { spot, .. } => before.at(spot.point).map(|e| e.id),
            Action::HoverAt { point } => before.at(*point).map(|e| e.id),
            Action::Stroke { .. } | Action::Play(_) | Action::React { .. } => None,
            Action::RunScript(_) | Action::Open(_) => None,
        };
        Self {
            before,
            target,
            expected: expected.or_else(|| Expected::by_default(action)),
            scope,
            allowed,
        }
    }
}

impl Executor {
    /// Performs an action and waits until its result shows, for at most two
    /// seconds, or longer while a long text arrives. Only [`Outcome::Confirmed`] is a success.
    pub fn execute_and_check(
        &self,
        action: AuthorizedAction,
        check: &Check<'_>,
    ) -> Result<Outcome, ActError> {
        let Some(expected) = &check.expected else {
            self.execute(action)?;
            self.give_back(false);
            return Ok(Outcome::NotConfirmed);
        };
        // Apps often hide a control and keep it. To the user it is gone.
        let hidden_is_gone = *expected == Expected::TargetGone;
        let before = if expected.is_about_target() {
            let (snapshot, target) = (check.before.id, check.target);
            self.look_at_target(hidden_is_gone, move |session| {
                session.watch_target(snapshot, target);
            })
        } else {
            Evidence::Window(check.before.clone())
        };
        self.execute(action)?;

        let done = Instant::now();
        loop {
            let after = if expected.is_about_target() {
                self.look_at_target(hidden_is_gone, |_| {})
            } else {
                self.reader
                    .snapshot(check.scope.clone(), check.allowed)
                    .map_or(Evidence::Missing, Evidence::Window)
            };
            let outcome = judge(expected, &before, &after);
            let limit = if is_arriving(expected, &before, &after) {
                let letters = match expected {
                    Expected::TargetGained(text) => text.expose().chars().count(),
                    _ => 0,
                };
                LONGEST + PER_LETTER * u32::try_from(letters).unwrap_or(u32::MAX).min(3000)
            } else {
                LIMIT
            };
            let is_over = done.elapsed() >= limit;
            let is_over = is_over || !self.watch.is_working();
            let is_over = is_over || !may_still_show(expected, &before, &after);
            if outcome == Outcome::Confirmed || is_over {
                let is_typed = matches!(expected, Expected::TargetGained(_));
                self.give_back(is_typed && outcome == Outcome::Confirmed);
                return Ok(outcome);
            }
            thread::sleep(PAUSE);
        }
    }

    /// Looks at the watched target, after `first` had a chance to change it.
    fn look_at_target(
        &self,
        hidden_is_gone: bool,
        first: impl FnOnce(&mut Session) + Send + 'static,
    ) -> Evidence {
        self.reader
            .ask(move |session, _| {
                first(session);
                Evidence::Target(session.look_at_watched(hidden_is_gone))
            })
            .unwrap_or(Evidence::Missing)
    }
}

impl Session {
    /// Without a target, forgets the one of the last action.
    fn watch_target(&mut self, snapshot: SnapshotId, target: Option<ElementId>) {
        let latest = self.latest.as_ref().filter(|l| l.id == snapshot);
        self.watched = latest
            .zip(target)
            .and_then(|(latest, id)| latest.live.get((id.0 as usize).checked_sub(1)?))
            .cloned();
    }

    fn look_at_watched(&self, hidden_is_gone: bool) -> TargetNow {
        let Some(element) = &self.watched else {
            return TargetNow::Unknown;
        };
        let node = match self.uia.refresh(element) {
            Ok(node) => node,
            Err(error) if error.code().0 as u32 == UIA_E_ELEMENTNOTAVAILABLE => {
                return TargetNow::Gone;
            }
            Err(_) => return TargetNow::Unknown,
        };
        if hidden_is_gone && self.uia.is_hidden(element) {
            return TargetNow::Gone;
        }
        let mut state = node.state;
        // Apps often claim the focus for several elements.
        state.focused = self
            .uia
            .focused()
            .is_ok_and(|(focus, _)| self.uia.is_same(&focus, element));
        let text = if state.is_password {
            None
        } else {
            self.uia.text(element)
        };
        TargetNow::Present { state, text }
    }
}
