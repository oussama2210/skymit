//! While a question is open, the user needs the mouse and keyboard to read and
//! answer, so using them does not stop the agent. Ctrl+C still does.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// So long after the last move, the user still looks for the mouse.
const HAND: Duration = Duration::from_secs(2);
/// After a click on the answer, the hand still moves the mouse a little.
const SETTLE: Duration = Duration::from_secs(1);

/// Only atomics, because the input hook must never wait.
#[derive(Debug)]
pub(crate) struct Pause {
    open: AtomicU32,
    resting: AtomicU32,
    yes: AtomicBool,
    no: AtomicBool,
    start: Instant,
    /// Milliseconds after `start`.
    settled: AtomicU64,
    /// The user used the mouse. Milliseconds after `start`, or 0 for never.
    used: AtomicU64,
}

impl Pause {
    pub(crate) fn new() -> Self {
        Self {
            open: AtomicU32::new(0),
            resting: AtomicU32::new(0),
            yes: AtomicBool::new(false),
            no: AtomicBool::new(false),
            start: Instant::now(),
            settled: AtomicU64::new(0),
            used: AtomicU64::new(0),
        }
    }

    /// The pause lasts until the result is dropped. The executor does nothing
    /// in the meantime.
    pub(crate) fn begin(&self) -> Paused<'_> {
        self.yes.store(false, Ordering::SeqCst);
        self.no.store(false, Ordering::SeqCst);
        self.open.fetch_add(1, Ordering::SeqCst);
        Paused(self)
    }

    /// Whether a question or a rest is open.
    pub(crate) fn is_open(&self) -> bool {
        self.is_asking() || self.resting.load(Ordering::SeqCst) > 0
    }

    pub(crate) fn is_asking(&self) -> bool {
        self.open.load(Ordering::SeqCst) > 0
    }

    /// Whether moving the mouse is harmless right now. Clicks and keys are not
    /// covered: they stop the agent as soon as the question is gone.
    pub(crate) fn may_move(&self, now: Instant) -> bool {
        self.is_open() || self.since_start(now) < self.settled.load(Ordering::SeqCst)
    }

    pub(crate) fn note_hand(&self, now: Instant) {
        self.used
            .store(self.since_start(now).max(1), Ordering::SeqCst);
    }

    /// Whether the user has just used the mouse, which they may do in a pause.
    pub(crate) fn has_hand(&self, now: Instant) -> bool {
        let used = self.used.load(Ordering::SeqCst);
        used > 0 && self.since_start(now) < used + HAND.as_millis() as u64
    }

    pub(crate) fn press_yes(&self) {
        self.yes.store(true, Ordering::SeqCst);
    }

    pub(crate) fn press_no(&self) {
        self.no.store(true, Ordering::SeqCst);
    }

    fn settle(&self) {
        let settled = self.since_start(Instant::now() + SETTLE);
        self.settled.store(settled, Ordering::SeqCst);
    }

    fn since_start(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.start).as_millis() as u64
    }
}

/// The agent does nothing until this is dropped, such as while a model thinks.
/// The user may use the computer, and only Ctrl+C stops the task.
#[derive(Debug)]
pub struct Rest(Arc<Pause>);

impl Rest {
    pub(crate) fn begin(pause: Arc<Pause>) -> Self {
        pause.resting.fetch_add(1, Ordering::SeqCst);
        Self(pause)
    }
}

impl Drop for Rest {
    fn drop(&mut self) {
        self.0.settle();
        self.0.resting.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Debug)]
pub(crate) struct Paused<'a>(&'a Pause);

impl Paused<'_> {
    /// Whether the user pressed the key for yes since the last call.
    pub(crate) fn take_yes(&self) -> bool {
        self.0.yes.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn take_no(&self) -> bool {
        self.0.no.swap(false, Ordering::SeqCst)
    }
}

impl Drop for Paused<'_> {
    fn drop(&mut self) {
        self.0.settle();
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}
