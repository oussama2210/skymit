use std::fmt;
use std::time::{Duration, Instant};

use crate::floor;
use crate::stop::RunTicket;
use crate::{
    Action, AppId, Apps, Assessment, Element, Open, Proposal, Risk, RiskClassifier, Run,
    SnapshotId, UiSnapshot, WindowInfo,
};

/// How long the user has to answer an approval prompt. No answer means no.
pub const APPROVAL_WINDOW: Duration = Duration::from_secs(30);

/// How long an authorised action may wait before it starts.
pub const START_WINDOW: Duration = Duration::from_secs(5);

/// Whether the model has finished its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseState {
    Streaming,
    /// Finished and valid.
    Complete,
}

/// How the user approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmedBy {
    Click,
    KeyPress,
    /// The user answered our spoken question. The words must come straight from
    /// the microphone and be checked by our own code, never by the model.
    Voice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotLive {
    #[error("the task was stopped or has ended")]
    Stopped,
    #[error("the permission is too old")]
    Expired,
}

/// The only way to get an [`AuthorizedAction`]. One gate serves one run.
pub struct Gate {
    run: Run,
    allowed_apps: Apps,
    classifier: Box<dyn RiskClassifier>,
}

#[derive(Debug)]
pub enum Verdict {
    Allowed(AuthorizedAction),
    NeedsApproval(PendingApproval),
    /// Needs approval, but the model is still answering. Submit the proposal
    /// again once the answer is complete.
    WaitForResponse,
    Refused(&'static str),
}

impl Gate {
    pub fn new(
        run: Run,
        allowed_apps: impl Into<Apps>,
        classifier: impl RiskClassifier + 'static,
    ) -> Self {
        Self {
            run,
            allowed_apps: allowed_apps.into(),
            classifier: Box::new(classifier),
        }
    }

    /// Lets this task use an app that it has just opened.
    /// Give only the app that was really opened, never the one that happens to be
    /// in front.
    pub fn allow_opened(&mut self, app: AppId) {
        self.allowed_apps.add(app);
    }

    pub fn run(&self) -> &Run {
        &self.run
    }

    pub fn review(
        &self,
        proposal: Proposal,
        snapshot: &UiSnapshot,
        response: ResponseState,
        now: Instant,
    ) -> Verdict {
        if !self.run.is_live() {
            return Verdict::Refused("the task was stopped");
        }

        let (floor, target) = floor::assess(&proposal, snapshot, &self.allowed_apps);
        if floor.risk == Risk::Refuse {
            return Verdict::Refused(floor.reason);
        }
        let extra = self
            .classifier
            .classify(&proposal.action, target, Some(&snapshot.window));
        let grant = Grant {
            ticket: self.run.ticket().clone(),
            snapshot: Some(snapshot.id),
            moved: match &proposal.action {
                Action::Drag { id, .. } => snapshot.elements.iter().find(|e| e.id == *id).cloned(),
                Action::Stroke { path, .. } => {
                    path.first().and_then(|start| snapshot.at(*start)).cloned()
                }
                _ => None,
            },
            action: proposal.action,
            target: target.cloned(),
            window: Some(snapshot.window.clone()),
            confirmed_by: None,
        };
        decide(grant, floor.stricter(extra), response, now)
    }

    /// The same for opening something, which needs no window to begin with.
    pub fn review_open(&self, what: Open, response: ResponseState, now: Instant) -> Verdict {
        if !self.run.is_live() {
            return Verdict::Refused("the task was stopped");
        }
        let floor = floor::open_rule(&what);
        let action = Action::Open(what);
        let extra = self.classifier.classify(&action, None, None);
        let grant = Grant {
            ticket: self.run.ticket().clone(),
            snapshot: None,
            action,
            moved: None,
            target: None,
            window: None,
            confirmed_by: None,
        };
        decide(grant, floor.stricter(extra), response, now)
    }
}

fn decide(grant: Grant, found: Assessment, response: ResponseState, now: Instant) -> Verdict {
    let Assessment { risk, reason } = found;
    match risk {
        Risk::Low | Risk::Normal => Verdict::Allowed(AuthorizedAction {
            grant,
            start_before: now + START_WINDOW,
        }),
        Risk::Confirm if response == ResponseState::Streaming => Verdict::WaitForResponse,
        Risk::Confirm => Verdict::NeedsApproval(PendingApproval {
            grant,
            reason,
            answer_before: now + APPROVAL_WINDOW,
        }),
        Risk::Refuse => Verdict::Refused(reason),
    }
}

impl fmt::Debug for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gate")
            .field("run", &self.run)
            .field("allowed_apps", &self.allowed_apps)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct Grant {
    ticket: RunTicket,
    snapshot: Option<SnapshotId>,
    action: Action,
    /// What a drag takes along. Its target is where that lands.
    moved: Option<Element>,
    target: Option<Element>,
    window: Option<WindowInfo>,
    confirmed_by: Option<ConfirmedBy>,
}

/// Waiting for the user. Dropping it means no.
///
/// Build the prompt from these methods. They describe the real target as Rust
/// saw it, not as the model described it.
#[derive(Debug)]
pub struct PendingApproval {
    grant: Grant,
    reason: &'static str,
    answer_before: Instant,
}

impl PendingApproval {
    pub fn action(&self) -> &Action {
        &self.grant.action
    }

    pub fn target(&self) -> Option<&Element> {
        self.grant.target.as_ref()
    }

    /// What a drag takes along.
    pub fn moved(&self) -> Option<&Element> {
        self.grant.moved.as_ref()
    }

    /// `None` for opening something.
    pub fn window(&self) -> Option<&WindowInfo> {
        self.grant.window.as_ref()
    }

    pub fn reason(&self) -> &'static str {
        self.reason
    }

    /// Later than this, the answer is no.
    pub fn answer_before(&self) -> Instant {
        self.answer_before
    }

    /// Call this only for a real answer by the user: a click, a key press, or a
    /// spoken yes as defined by `spoken_answer` in the `safety` crate.
    pub fn approve(mut self, by: ConfirmedBy, now: Instant) -> Result<AuthorizedAction, NotLive> {
        check(&self.grant.ticket, self.answer_before, now)?;
        self.grant.confirmed_by = Some(by);
        Ok(AuthorizedAction {
            grant: self.grant,
            start_before: now + START_WINDOW,
        })
    }
}

/// Permission to perform one action once. It cannot be built, copied or changed
/// outside this module.
#[derive(Debug)]
pub struct AuthorizedAction {
    grant: Grant,
    start_before: Instant,
}

impl AuthorizedAction {
    /// Uses up the permission. Fails if the task was stopped or it is too old.
    pub fn begin(self, now: Instant) -> Result<ActionInProgress, NotLive> {
        check(&self.grant.ticket, self.start_before, now)?;
        Ok(ActionInProgress { grant: self.grant })
    }
}

/// An action that has started. The executor must call
/// [`ActionInProgress::next_batch`] before **every** batch of input events.
#[derive(Debug)]
pub struct ActionInProgress {
    grant: Grant,
}

impl ActionInProgress {
    /// The action, if the task has not been stopped. This is the only way to
    /// read it, so the check cannot be forgotten.
    pub fn next_batch(&self) -> Result<&Action, NotLive> {
        if self.grant.ticket.is_live() {
            Ok(&self.grant.action)
        } else {
            Err(NotLive::Stopped)
        }
    }

    /// The snapshot that the gate judged. Element ids belong to it. `None` for
    /// opening something.
    pub fn snapshot(&self) -> Option<SnapshotId> {
        self.grant.snapshot
    }

    /// The element as the gate saw it. Compare it with the screen just before
    /// acting, because the screen may have changed since.
    pub fn target(&self) -> Option<&Element> {
        self.grant.target.as_ref()
    }

    /// What a drag takes along.
    pub fn moved(&self) -> Option<&Element> {
        self.grant.moved.as_ref()
    }

    /// `None` for opening something.
    pub fn window(&self) -> Option<&WindowInfo> {
        self.grant.window.as_ref()
    }

    /// `None` when the gate allowed it without asking.
    pub fn confirmed_by(&self) -> Option<ConfirmedBy> {
        self.grant.confirmed_by
    }
}

fn check(ticket: &RunTicket, deadline: Instant, now: Instant) -> Result<(), NotLive> {
    if !ticket.is_live() {
        Err(NotLive::Stopped)
    } else if now > deadline {
        Err(NotLive::Expired)
    } else {
        Ok(())
    }
}

/// Performs input. Accepts nothing but an [`AuthorizedAction`].
pub trait InputSink {
    type Error;

    fn execute(&self, action: AuthorizedAction) -> Result<(), Self::Error>;

    /// Releases every key and button that we hold down.
    fn release_all(&self);
}
