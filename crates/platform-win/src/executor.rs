//! Performs the actions that the gate has allowed.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use skymitt_core::{
    Action, ActionInProgress, AuthorizedAction, Button, InputSink, Key, KeyCombo, Modifiers,
    NotLive, ScreenPoint,
};

use crate::clipboard::Borrowed;
use crate::events::Batch;
use crate::inject::Injector;
use crate::play::Watch;
use crate::reader::{Session, Turn};
use crate::{HookDead, InputWatch, UiReader, act, events};

/// Why an action was not performed, or not completely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error(transparent)]
    NotLive(#[from] NotLive),
    #[error(transparent)]
    HookDead(#[from] HookDead),
    #[error("a question to the user is still open")]
    Asking,
    #[error("the action is based on an old view of the screen")]
    OldSnapshot,
    #[error("the window or the target is gone")]
    Gone,
    #[error("the target is not what it was")]
    Changed,
    #[error("the target is switched off")]
    Disabled,
    #[error(
        "something else is in front of the target. If a menu or a list is open, close it with press esc, or use what is in it"
    )]
    Covered,
    #[error("the keyboard focus is somewhere else")]
    FocusMoved,
    #[error("this is a password field")]
    Password,
    #[error(
        "the mouse pointer is free, so say where, as in: play at 300,200 = Fire: left-mouse. In a 3D game, click into it first, so that it takes the pointer"
    )]
    PointerFree,
    #[error("nothing like that appeared in time, so there was no reaction")]
    NeverCame,
    #[error("a key or mouse button is held down")]
    KeyHeld,
    #[error("this cannot be done here")]
    Unsupported,
    #[error("Windows refused the input")]
    Blocked,
    #[error("the app did not answer in time")]
    NoAnswer,
    #[error(
        "this program takes no scripts. Only Photoshop, Illustrator, InDesign and After Effects do, so use the other steps here"
    )]
    NoScripts,
    #[error("Windows does not know how to reach this program with a script")]
    NotReachable,
    #[error("the script is too long for this program, so do it in several parts")]
    ScriptTooLong,
    #[error("the program does not take a script now. Maybe a dialog is open in it")]
    ProgramBusy,
    #[error("the script has an error")]
    ScriptFailed,
    #[error("the script is still running, so wait and look again")]
    StillRunning,
}

impl Problem {
    pub(crate) fn maybe_done(self) -> ActError {
        ActError {
            problem: self,
            may_have_acted: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActError {
    pub problem: Problem,
    /// The action may have happened, or a part of it. Look at the screen
    /// before trying again.
    pub may_have_acted: bool,
}

impl fmt::Display for ActError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.problem.fmt(f)?;
        if self.may_have_acted && self.problem != Problem::NeverCame {
            f.write_str(", but some of it may have happened")?;
        }
        Ok(())
    }
}

impl std::error::Error for ActError {}

impl<P: Into<Problem>> From<P> for ActError {
    fn from(problem: P) -> Self {
        Self {
            problem: problem.into(),
            may_have_acted: false,
        }
    }
}

/// The mouse and keyboard of the agent.
#[derive(Debug)]
pub struct Executor {
    pub(crate) watch: Arc<InputWatch>,
    pub(crate) reader: Arc<UiReader>,
    /// The user's clipboard, while a text is being pasted.
    borrowed: Mutex<Option<Borrowed>>,
    /// What a program said to the last script: a result, or an error.
    pub(crate) said: Mutex<Option<String>>,
}

impl Executor {
    /// `reader` must be the one that takes the snapshots.
    pub fn new(watch: Arc<InputWatch>, reader: Arc<UiReader>) -> Self {
        Self {
            watch,
            reader,
            borrowed: Mutex::default(),
            said: Mutex::default(),
        }
    }

    fn perform(&self, action: &Arc<ActionInProgress>) -> Result<(), ActError> {
        self.give_back(false);
        self.watch.verify_hook()?;
        match action.next_batch()?.clone() {
            Action::ClickElement { click, .. } => {
                self.ask(action, move |session, action, turn, injector| {
                    act::click(session, action, click, turn, injector)
                })
            }
            Action::SetText { text, .. } => self.ask(action, move |session, action, turn, _| {
                act::set_text(session, action, text.expose(), turn)
            }),
            Action::TypeText { text } => self.write(action, text.expose()),
            Action::Press(combo) => {
                let events = events::combo(combo).ok_or(Problem::Unsupported)?;
                self.keys(action, vec![vec![events]])
            }
            Action::Hover { .. } => self.ask(action, |session, action, turn, injector| {
                act::hover(session, action, turn, injector)
            }),
            Action::Drag { .. } => self.ask(action, |session, action, turn, injector| {
                act::drag(session, action, turn, injector)
            }),
            Action::ClickAt { spot, click } => {
                let point = spot.point;
                self.ask(action, move |session, action, turn, injector| {
                    act::at_point(session, action, point, Some(click), turn, injector)
                })
            }
            Action::HoverAt { point } => {
                self.ask(action, move |session, action, turn, injector| {
                    act::at_point(session, action, point, None, turn, injector)
                })
            }
            Action::Stroke { path, button, .. } => self.stroke(action, path, button),
            Action::Play(play) => self.play(action, play, None),
            Action::React {
                area,
                when,
                reply,
                time,
                once,
            } => {
                let watch = Watch {
                    area,
                    when,
                    time,
                    once,
                };
                self.play(action, reply, Some(&watch))
            }
            Action::Scroll {
                direction, steps, ..
            } => self.ask(action, move |session, action, turn, injector| {
                act::scroll(session, action, direction, steps, turn, injector)
            }),
            Action::RunScript(code) => self.run_script(action, code.expose()),
            // Takes longer than the other actions. See `open_and_check`.
            Action::Open(_) => Err(Problem::Unsupported.into()),
        }
    }

    fn keys(
        &self,
        action: &Arc<ActionInProgress>,
        groups: Vec<Vec<Batch>>,
    ) -> Result<(), ActError> {
        for (i, group) in groups.into_iter().enumerate() {
            self.ask(action, move |session, action, turn, injector| {
                act::keys(session, action, &group, i == 0, turn, injector)
            })
            .map_err(|error| ActError {
                may_have_acted: error.may_have_acted || i > 0,
                ..error
            })?;
        }
        Ok(())
    }

    /// Pastes into a text field, because an app that is slow for a moment mixes
    /// up fast typing. Everything else gets keys.
    fn write(&self, action: &Arc<ActionInProgress>, text: &str) -> Result<(), ActError> {
        // One letter cannot be mixed up. Enter at the end may send something.
        let is_worth_it = text.chars().nth(1).is_some() && !text.ends_with(['\n', '\r']);
        if is_worth_it
            && self.ask(action, |session, action, _, _| {
                act::takes_paste(session, action)
            })?
            && let Some(mut borrowed) = Borrowed::lend_for(text)
        {
            let paste = events::combo(KeyCombo {
                modifiers: Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
                key: Key::Char('v'),
            })
            .ok_or(Problem::Unsupported)?;
            let result = self.keys(action, vec![vec![paste]]);
            if result.map_or_else(|error| error.may_have_acted, |()| true) {
                borrowed.pasted();
            }
            *self.borrowed() = Some(borrowed);
            return result;
        }
        self.keys(action, events::text(text))
    }

    /// Gives the user's clipboard back. If the text has not arrived, this waits
    /// until even a slow app must have read it.
    pub(crate) fn give_back(&self, has_arrived: bool) {
        let borrowed = self.borrowed().take();
        if let Some(mut borrowed) = borrowed
            && has_arrived
        {
            borrowed.arrived();
        }
    }

    fn borrowed(&self) -> std::sync::MutexGuard<'_, Option<Borrowed>> {
        self.borrowed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A long line takes longer than one job may take.
    fn stroke(
        &self,
        action: &Arc<ActionInProgress>,
        path: Vec<ScreenPoint>,
        button: Button,
    ) -> Result<(), ActError> {
        const PARTS_IN_A_JOB: usize = 14;
        let (parts, release) = self.ask(action, move |session, action, _, _| {
            act::plan_stroke(session, action, &path, button)
        })?;
        for (i, some) in parts.chunks(PARTS_IN_A_JOB).enumerate() {
            let some = some.to_vec();
            self.ask(action, move |session, action, turn, injector| {
                act::stroke(session, action, &some, release, i == 0, turn, injector)
            })
            .map_err(|error| ActError {
                may_have_acted: error.may_have_acted || i > 0,
                ..error
            })?;
        }
        Ok(())
    }

    pub(crate) fn ask<T: Send + 'static>(
        &self,
        action: &Arc<ActionInProgress>,
        job: impl FnOnce(&mut Session, &ActionInProgress, &Turn, &Injector) -> Result<T, ActError>
        + Send
        + 'static,
    ) -> Result<T, ActError> {
        // The user's own input does not stop us now, so we must not act.
        if self.watch.is_paused() {
            return Err(Problem::Asking.into());
        }
        let action = action.clone();
        // Not the watch itself: a stuck thread must not keep it alive.
        let injector = self.watch.injector().clone();
        self.reader
            .ask(move |session, turn| job(session, &action, turn, &injector))
            .unwrap_or_else(|missing| {
                Err(ActError {
                    problem: Problem::NoAnswer,
                    may_have_acted: missing.may_have_acted,
                })
            })
    }
}

impl InputSink for Executor {
    type Error = ActError;

    fn execute(&self, action: AuthorizedAction) -> Result<(), ActError> {
        let action = Arc::new(action.begin(Instant::now())?);
        let result = self.perform(&action);
        if result.is_err() {
            self.release_all();
            self.give_back(false);
        }
        result
    }

    fn release_all(&self) {
        self.watch.release_all();
    }
}
