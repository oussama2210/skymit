use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Stops the agent. Share clones of one token between the input hook, the gate
/// and the executor.
///
/// The counter is even while the agent is idle and odd while it works on a
/// task. One number answers both "is it working?" and "is this task still
/// allowed?", so the two can never disagree.
#[derive(Debug, Clone, Default)]
pub struct StopToken {
    epoch: Arc<AtomicU64>,
}

impl StopToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a task. Returns `None` if one is already running.
    ///
    /// Call this only when the user starts a task, never to continue one that
    /// was stopped.
    pub fn begin_run(&self) -> Option<Run> {
        let idle = self.epoch.load(Ordering::SeqCst);
        if is_working(idle) {
            return None;
        }
        self.epoch
            .compare_exchange(idle, idle + 1, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        Some(Run {
            ticket: RunTicket {
                token: self.clone(),
                epoch: idle + 1,
            },
        })
    }

    /// Ends the current task for good. Returns `true` if one was running, which
    /// tells the input hook to swallow the Ctrl+C that caused this.
    ///
    /// Only touches an atomic, so it is safe to call from the hook.
    pub fn stop(&self) -> bool {
        self.epoch
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |epoch| {
                is_working(epoch).then(|| epoch + 1)
            })
            .is_ok()
    }

    pub fn is_working(&self) -> bool {
        is_working(self.epoch.load(Ordering::SeqCst))
    }
}

fn is_working(epoch: u64) -> bool {
    epoch % 2 == 1
}

/// One task, from the user's command until it ends. Dropping it ends the task.
#[derive(Debug)]
pub struct Run {
    ticket: RunTicket,
}

impl Run {
    pub fn is_live(&self) -> bool {
        self.ticket.is_live()
    }

    pub(crate) fn ticket(&self) -> &RunTicket {
        &self.ticket
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Fails when the user already stopped it, which is fine. A newer run
        // has another epoch, so this can never end someone else's task.
        let epoch = self.ticket.epoch;
        let _ = self.ticket.token.epoch.compare_exchange(
            epoch,
            epoch + 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }
}

/// Ties an action to the run it was approved in. Holds its own token, so it
/// cannot be checked against the wrong one.
#[derive(Debug, Clone)]
pub(crate) struct RunTicket {
    token: StopToken,
    epoch: u64,
}

impl RunTicket {
    pub(crate) fn is_live(&self) -> bool {
        self.token.epoch.load(Ordering::SeqCst) == self.epoch
    }
}
