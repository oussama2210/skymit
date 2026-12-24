//! Reads a window on a thread of its own, and never waits longer than
//! [`HARD_LIMIT`] for an answer from the app.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{Apps, Scope, SnapshotId, UiSnapshot, UiTree};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{IUIAutomationElement, UIA_E_TIMEOUT};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};

use crate::uia::{Com, Reading, Uia, Walk};
use crate::{tree, window};

/// An app that gives no answer for this long may not hold the agent any longer.
const HARD_LIMIT: Duration = Duration::from_millis(500);

/// The same for an app that has just answered, so it is slow and not frozen. The
/// address bar of a folder window takes 100 to 500 ms on battery.
const SLOW_LIMIT: Duration = Duration::from_millis(900);

/// The end of a job that gets answers all the time.
const LONGEST_JOB: Duration = Duration::from_millis(1800);

/// One look may take so many jobs. Each one goes on where the last one stopped,
/// because on battery Windows can make everything several times slower.
const PARTS: u32 = 4;

/// No new question in the last part of a reading job.
const FINISH_TIME: Duration = Duration::from_millis(100);

/// Windows gives up on an app after this time. Shorter than the hard limit, so
/// that the thread is normally free again before the agent stops waiting.
const APP_LIMIT_MS: u32 = 400;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("there is no window to read")]
    NoWindow,
    #[error("this app is not on your list")]
    NotAllowed,
    #[error("this window runs as administrator")]
    Elevated,
    #[error(
        "this program may freeze for minutes when another one reads its window, so I do not use it yet"
    )]
    MayFreeze,
    #[error("the app did not answer in time")]
    NotResponding,
    #[error("the window is behind another one, or it just closed")]
    NotInFront,
    #[error("the window could not be read")]
    Failed,
}

/// Runs on the reader's thread.
type Job = Box<dyn FnOnce(&mut Session) + Send>;

/// What the reader's thread keeps between jobs.
pub(crate) struct Session {
    pub uia: Uia,
    /// Only the latest snapshot can be acted on.
    pub latest: Option<Latest>,
    /// A look that needs another job.
    unfinished: Option<Unfinished>,
    /// The element that the current action types into.
    pub typing_into: Option<IUIAutomationElement>,
    /// The target of the action that is being checked.
    pub watched: Option<IUIAutomationElement>,
}

struct Unfinished {
    target: window::Target,
    taken_at: Instant,
    reading: Reading,
    walk: Walk,
    is_complete: bool,
}

/// The links from a snapshot back to the app.
pub(crate) struct Latest {
    pub id: SnapshotId,
    pub window: HWND,
    pub process: u32,
    /// In the order of the element ids, which start at 1.
    pub live: Vec<IUIAutomationElement>,
    /// The names that the app gave them. Ours can be a whole sentence.
    pub names: Vec<String>,
}

/// Lets a job act at most once, and never after the agent stopped waiting.
#[derive(Debug, Clone)]
pub(crate) struct Turn {
    state: Arc<AtomicU8>,
    pulse: Pulse,
}

/// When a job last got an answer from an app.
#[derive(Debug, Clone)]
pub(crate) struct Pulse {
    start: Instant,
    /// In milliseconds after the start. Zero means no answer yet.
    last: Arc<AtomicU32>,
}

impl Pulse {
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
            last: Arc::default(),
        }
    }

    pub(crate) fn beat(&self) {
        let now = u32::try_from(self.start.elapsed().as_millis()).unwrap_or(u32::MAX);
        self.last.store(now.max(1), Ordering::SeqCst);
    }

    fn deadline(&self) -> Instant {
        let wait = match self.last.load(Ordering::SeqCst) {
            0 => HARD_LIMIT,
            last => Duration::from_millis(last.into()) + SLOW_LIMIT,
        };
        self.start + wait.min(LONGEST_JOB)
    }
}

const WAITING: u8 = 0;
const ACTING: u8 = 1;
const GIVEN_UP: u8 = 2;

impl Turn {
    fn new(pulse: Pulse) -> Self {
        Self {
            state: Arc::default(),
            pulse,
        }
    }

    /// Until when the agent waits. Moves on with every answer of the app.
    pub(crate) fn deadline(&self) -> Instant {
        self.pulse.deadline()
    }

    /// When to stop asking new questions and leave the rest to the next job.
    fn reading_ends(&self) -> Instant {
        self.pulse.start + HARD_LIMIT - FINISH_TIME
    }

    /// Call this right before acting. `false` means that it is too late.
    pub(crate) fn take(&self) -> bool {
        self.leave_waiting(ACTING)
    }

    /// `false` means that the job has already begun to act.
    fn give_up(&self) -> bool {
        self.leave_waiting(GIVEN_UP)
    }

    fn leave_waiting(&self, to: u8) -> bool {
        self.state
            .compare_exchange(WAITING, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

/// The app gave no answer for as long as the hard limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoAnswer {
    pub is_timeout: bool,
    pub may_have_acted: bool,
}

/// Reads windows through UI Automation.
#[derive(Debug)]
pub struct UiReader {
    worker: Mutex<mpsc::Sender<Job>>,
}

impl UiReader {
    /// Waits until Windows is ready to read, so that the first snapshot does not
    /// spend its time on that.
    pub fn start() -> Self {
        let worker = start_worker();
        let (ready, started) = mpsc::channel();
        let _ = worker.send(Box::new(move |_| {
            let _ = ready.send(());
        }));
        // An error means that the thread has ended. The first snapshot says so.
        let _ = started.recv();
        Self {
            worker: Mutex::new(worker),
        }
    }

    /// Runs a job on the reader's thread and waits for it, as long as the app
    /// answers.
    pub(crate) fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Session, &Turn) -> T + Send + 'static,
    ) -> Result<T, NoAnswer> {
        let turn = Turn::new(Pulse::new());
        let (reply, answer) = mpsc::channel();
        let mut worker = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        let job_turn = turn.clone();
        // If the thread has ended, the answer below says so.
        let _ = worker.send(Box::new(move |session| {
            if Instant::now() < job_turn.deadline() {
                session.uia.pulse = job_turn.pulse.clone();
                let _ = reply.send(job(session, &job_turn));
            }
        }));
        let result = loop {
            let left = turn.deadline().saturating_duration_since(Instant::now());
            match answer.recv_timeout(left) {
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < turn.deadline() => {}
                result => break result,
            }
        };
        result.map_err(|error| {
            // The thread is stuck in a frozen app, or it has ended. Leave it:
            // it stops by itself once Windows gives up on that app.
            *worker = start_worker();
            NoAnswer {
                is_timeout: error == mpsc::RecvTimeoutError::Timeout,
                may_have_acted: !turn.give_up(),
            }
        })
    }
}

impl UiReader {
    /// Only the window and the element with the focus, marked as incomplete.
    /// `None` if that is not clear. Then take a whole snapshot.
    pub fn focus(&self, scope: Scope, allowed: &Apps) -> Option<UiSnapshot> {
        let allowed = allowed.clone();
        self.ask(move |session, _| {
            session.latest = None;
            session.unfinished = None;
            let target = window::find(&scope, &allowed).ok()?;
            let (mut reading, taken_at) = (Reading::default(), Instant::now());
            let is_clear = session.uia.read_focus(&target, &mut reading).ok()?;
            is_clear.then(|| session.finish(target, taken_at, &reading, false))
        })
        .ok()?
    }
}

impl UiTree for UiReader {
    type Error = ReadError;

    fn snapshot(&self, scope: Scope, allowed: &Apps) -> Result<UiSnapshot, ReadError> {
        let allowed = allowed.clone();
        let failed = |missing: NoAnswer| {
            Err(if missing.is_timeout {
                ReadError::NotResponding
            } else {
                ReadError::Failed
            })
        };
        let mut found = self
            .ask(move |session, turn| {
                let until = turn.reading_ends();
                begin(session, &scope, &allowed)?;
                go_on(session, until, false)
            })
            .unwrap_or_else(failed)?;
        for part in 2..=PARTS {
            if found.is_some() {
                break;
            }
            found = self
                .ask(move |session, turn| go_on(session, turn.reading_ends(), part == PARTS))
                .unwrap_or_else(failed)?;
        }
        found.ok_or(ReadError::Failed)
    }
}

fn start_worker() -> mpsc::Sender<Job> {
    let (sender, jobs) = mpsc::channel();
    // If this fails, sending the first job fails too and is reported there.
    let _ = thread::Builder::new()
        .name("ui-reader".into())
        .spawn(move || work(&jobs));
    sender
}

fn work(jobs: &mpsc::Receiver<Job>) {
    // SAFETY: only changes this thread. Without it, positions would be scaled.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let Ok(com) = Com::start() else { return };
    let Ok(uia) = Uia::new(&com, APP_LIMIT_MS) else {
        return;
    };
    let mut session = Session {
        uia,
        latest: None,
        unfinished: None,
        typing_into: None,
        watched: None,
    };
    for job in jobs {
        job(&mut session);
    }
}

fn begin(session: &mut Session, scope: &Scope, allowed: &Apps) -> Result<(), ReadError> {
    session.latest = None;
    session.unfinished = None;
    let mut target = window::find(scope, allowed)?;
    // They are taken from the end.
    target.popups.reverse();
    session.unfinished = Some(Unfinished {
        taken_at: Instant::now(),
        reading: Reading::default(),
        walk: session.uia.begin(target.window).map_err(read_error)?,
        is_complete: true,
        target,
    });
    Ok(())
}

#[expect(clippy::needless_pass_by_value, reason = "used with map_err")]
fn read_error(error: windows::core::Error) -> ReadError {
    if error.code().0 as u32 == UIA_E_TIMEOUT {
        ReadError::NotResponding
    } else {
        ReadError::Failed
    }
}

/// `None` if the look needs another job. The last job returns what there is,
/// marked as incomplete.
/// No new question after `deadline`.
fn go_on(
    session: &mut Session,
    deadline: Instant,
    is_last: bool,
) -> Result<Option<UiSnapshot>, ReadError> {
    let uia = &session.uia;
    let mut look = session.unfinished.take().ok_or(ReadError::Failed)?;
    // It answered in the job before this one.
    uia.pulse.beat();
    loop {
        let is_over = match uia.go_on(&mut look.walk, deadline, &mut look.reading) {
            Ok(is_over) => is_over,
            Err(error) if look.reading.nodes.len() < 2 => return Err(read_error(error)),
            Err(_) => {
                look.is_complete = false;
                true
            }
        };
        if !is_over && !is_last {
            session.unfinished = Some(look);
            return Ok(None);
        }
        look.is_complete &= is_over && look.walk.is_complete;
        // A menu may close while we read. The window itself is still useful.
        let Some(popup) = look.target.popups.pop() else {
            break;
        };
        if look.reading.windows.contains(&popup) {
            continue;
        }
        match uia.begin(popup) {
            Ok(walk) => look.walk = walk,
            Err(_) => look.is_complete = false,
        }
    }
    let Unfinished {
        target,
        taken_at,
        mut reading,
        is_complete: complete,
        ..
    } = look;
    let complete = uia.settle_focus(&mut reading, target.is_in_front)
        && !tree::is_focus_unread(&reading.nodes)
        && complete;
    Ok(Some(session.finish(target, taken_at, &reading, complete)))
}

impl Session {
    /// Keeps the links to the app, and gives the rest to the agent.
    fn finish(
        &mut self,
        target: window::Target,
        taken_at: Instant,
        reading: &Reading,
        complete: bool,
    ) -> UiSnapshot {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);

        let found = tree::select(&reading.nodes);
        let id = SnapshotId(NEXT_ID.fetch_add(1, Ordering::Relaxed));
        self.latest = Some(Latest {
            id,
            window: target.window,
            process: target.process,
            live: found
                .positions
                .iter()
                .map(|&position| reading.live[position].clone())
                .collect(),
            names: found
                .positions
                .iter()
                .map(|&position| reading.nodes[position].name.clone())
                .collect(),
        });
        UiSnapshot {
            id,
            taken_at,
            window: target.info,
            elements: found.elements,
            truncated: found.truncated || !complete,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_acts_once_and_never_after_the_agent_gave_up() {
        let turn = Turn::new(Pulse::new());
        assert!(turn.take());
        assert!(!turn.take());
        assert!(!turn.give_up(), "it may have acted");

        let turn = Turn::new(Pulse::new());
        assert!(turn.give_up());
        assert!(!turn.take(), "too late to act");
    }

    fn session_job(steps: u32, step_ms: u64, beats: bool) -> (Result<(), NoAnswer>, Duration) {
        let reader = UiReader::start();
        let start = Instant::now();
        let result = reader.ask(move |session, _| {
            for _ in 0..steps {
                thread::sleep(Duration::from_millis(step_ms));
                if beats {
                    session.uia.pulse.beat();
                }
            }
        });
        (result, start.elapsed())
    }

    #[test]
    fn a_slow_app_is_not_a_frozen_app() {
        let (slow, _) = session_job(4, 200, true);
        assert!(slow.is_ok(), "it answered all the time");

        let (frozen, time) = session_job(1, 900, false);
        assert!(frozen.expect_err("no answer").is_timeout);
        assert!(time < Duration::from_millis(750), "{time:?}");

        let (endless, time) = session_job(20, 200, true);
        assert!(endless.expect_err("too long").is_timeout);
        assert!(time < Duration::from_millis(2200), "{time:?}");
    }
}
