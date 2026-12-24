//! Asks the user, and turns a real yes into permission.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{AuthorizedAction, ConfirmedBy, PendingApproval, Prompt};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LBUTTON, VK_SHIFT};

use crate::watch::is_down;
use crate::{InputWatch, Overlay};

const GLANCE: Duration = Duration::from_millis(20);
/// How long the keys of the answer may stay down.
const RELEASE: Duration = Duration::from_secs(1);
/// How long the box may take to go away. Until then it can cover the target.
const CLEAR: Duration = Duration::from_millis(500);

/// Why the action must not be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Declined {
    #[error("you said no")]
    No,
    #[error("there was no answer in time, which means no")]
    NoAnswer,
    #[error("the task was stopped")]
    Stopped,
}

/// A question that is on the screen.
#[derive(Debug)]
pub(crate) struct Question {
    pub prompt: Prompt,
    pub until: Instant,
    pub reply: Sender<Result<ConfirmedBy, Declined>>,
}

/// Only one question at a time.
static ASKING: Mutex<()> = Mutex::new(());

impl Overlay {
    /// Shows `prompt` and waits for the answer. Blocks for up to 30 seconds, so
    /// never call it on an async runtime.
    ///
    /// Yes is a click or Ctrl+Shift+Y by a person. Input that a program sends
    /// cannot say yes. No answer means no. While the question is open, the user
    /// can use the computer without stopping the task, the executor refuses to
    /// act, and Ctrl+C still stops everything.
    ///
    /// `watch` must be the one that began the task.
    pub fn ask(
        &self,
        watch: &InputWatch,
        pending: PendingApproval,
        prompt: Prompt,
    ) -> Result<AuthorizedAction, Declined> {
        let _only = ASKING.lock().unwrap_or_else(PoisonError::into_inner);
        // Ctrl+C must work before we let the user's other input pass.
        watch.verify_hook().map_err(|_| Declined::Stopped)?;
        let paused = watch.pause();
        let until = pending.answer_before();
        let (reply, replies) = mpsc::channel();
        self.open_question(Question {
            prompt,
            until,
            reply,
        });
        let answer = loop {
            match replies.recv_timeout(GLANCE) {
                Ok(answer) => break answer,
                Err(RecvTimeoutError::Disconnected) => break Err(Declined::Stopped),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !watch.is_working() {
                break Err(Declined::Stopped);
            }
            if Instant::now() > until {
                break Err(Declined::NoAnswer);
            }
            if paused.take_no() {
                break Err(Declined::No);
            }
            if paused.take_yes() {
                self.press_yes();
            }
        };
        self.close_question();
        // The overlay lets go of its end once the box is off the screen.
        let clear = Instant::now() + CLEAR;
        while replies
            .recv_timeout(clear.saturating_duration_since(Instant::now()))
            .is_ok()
        {}
        let by = answer?;

        // Held keys would stop the task, or mix with what the agent types.
        let released = Instant::now() + RELEASE;
        let keys = [VK_CONTROL, VK_SHIFT, VK_LBUTTON];
        while keys.iter().any(|key| is_down(key.0)) && Instant::now() < released {
            thread::sleep(Duration::from_millis(5));
        }
        drop(paused);
        pending
            .approve(by, Instant::now())
            .map_err(|_| Declined::Stopped)
    }
}
