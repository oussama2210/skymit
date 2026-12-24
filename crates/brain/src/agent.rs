//! One task, from the first look at the screen to the last check.
//!
//! look -> plan -> gate -> ask if needed -> act -> check -> look again

use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{
    Action, AppId, AuthorizedAction, Expected, Gate, Outcome, PendingApproval, Proposal,
    ResponseState, UiSnapshot, Verdict,
};

/// One thing to do, and how to tell that it worked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub action: Action,
    pub expected: Option<Expected>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Act(Step),
    /// What is needed is not on the screen yet. Says what is missing.
    LookAgain(String),
    /// The same, but it may take this long.
    WaitUpTo(Duration, String),
    Done(String),
    GiveUp(String),
}

/// What became of a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    /// It was performed. Only [`Outcome::Confirmed`] is a success.
    Performed(Outcome),
    Failed(Slip),
    /// The gate said no, and will say no again.
    Refused(&'static str),
}

/// Why an action was not performed, or not completely.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slip {
    pub why: String,
    /// Some of it may have happened, so it must not simply be done again.
    pub may_have_acted: bool,
}

/// Chooses the steps. It has no say in what is allowed.
pub trait Planner {
    /// `seen` is `None` if the window could not be read. May be called several
    /// times before a step is performed.
    fn next(&mut self, seen: Option<&UiSnapshot>) -> Next;

    /// Whether the next step needs only the window and the focus. Reading that is
    /// much faster than reading everything.
    fn needs_only_focus(&self) -> bool {
        false
    }

    /// Called once after every step.
    fn learn(&mut self, happened: &Happened);
}

/// What [`World::act`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acted {
    pub outcome: Outcome,
    /// The app that this step opened, if it is really in front. The task may use
    /// it from now on.
    pub opened: Option<AppId>,
}

/// Why the user's answer was not a yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum No {
    Declined,
    NoAnswer,
    Stopped,
}

/// The screen, the hands and the user.
pub trait World {
    /// The error says why the window cannot be read.
    fn look(&mut self) -> Result<UiSnapshot, String>;

    /// Enough to type or to press a key: the window and the element with the
    /// focus. Marked as incomplete.
    fn look_at_focus(&mut self) -> Result<UiSnapshot, String> {
        self.look()
    }

    /// Only a real answer by the user may turn this into permission.
    fn ask(&mut self, pending: PendingApproval) -> Result<AuthorizedAction, No>;

    /// Performs a step that was planned for `seen`, and checks the result.
    /// `seen` can only be `None` for opening something.
    fn act(
        &mut self,
        action: AuthorizedAction,
        step: &Step,
        seen: Option<&UiSnapshot>,
    ) -> Result<Acted, Slip>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub steps: u32,
    /// Scrolling costs little, and a long page needs a lot of it.
    pub scrolls: u32,
    pub time: Duration,
    pub failures_in_a_row: u32,
    /// How long to wait for something that is not on the screen yet.
    pub patience: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            steps: 50,
            scrolls: 400,
            time: Duration::from_secs(5 * 60),
            failures_in_a_row: 3,
            patience: Duration::from_secs(5),
        }
    }
}

/// How a task ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Done(String),
    GaveUp(String),
    No(No),
}

const PAUSE: Duration = Duration::from_millis(150);

/// Runs one task. Blocks, so never call it on an async runtime.
pub fn drive(
    gate: &mut Gate,
    planner: &mut impl Planner,
    world: &mut impl World,
    limits: Limits,
) -> End {
    let started = Instant::now();
    let (mut steps, mut scrolls) = (0, 0);
    let mut failures = 0;
    loop {
        let (step, seen) = match plan(gate, planner, world, limits, started) {
            Ok(planned) => planned,
            Err(end) => return end,
        };
        let (count, most) = match step.action {
            Action::Scroll { .. } => (&mut scrolls, limits.scrolls),
            _ => (&mut steps, limits.steps),
        };
        if *count == most {
            return End::GaveUp(format!("it took more than {most} steps"));
        }
        *count += 1;

        let happened = match perform(gate, world, &step, seen.as_ref()) {
            Ok(happened) => happened,
            Err(no) => return End::No(no),
        };
        if !gate.run().is_live() {
            return End::No(No::Stopped);
        }
        planner.learn(&happened);
        let why = match happened {
            Happened::Performed(Outcome::Confirmed | Outcome::NotConfirmed) => {
                failures = 0;
                continue;
            }
            Happened::Performed(Outcome::Contradicted) => "it did not work".to_owned(),
            Happened::Failed(slip) => slip.why,
            Happened::Refused(why) => why.to_owned(),
        };
        failures += 1;
        if failures >= limits.failures_in_a_row {
            return End::GaveUp(why);
        }
        // Something may have been in the way for a moment.
        thread::sleep(PAUSE);
    }
}

/// Looks at the screen until there is something to do.
fn plan(
    gate: &Gate,
    planner: &mut impl Planner,
    world: &mut impl World,
    limits: Limits,
    started: Instant,
) -> Result<(Step, Option<UiSnapshot>), End> {
    let since = Instant::now();
    loop {
        if !gate.run().is_live() {
            return Err(End::No(No::Stopped));
        }
        if started.elapsed() > limits.time {
            return Err(End::GaveUp("it took too long".to_owned()));
        }
        let seen = if planner.needs_only_focus() {
            world.look_at_focus()
        } else {
            world.look()
        };
        let missing = match (planner.next(seen.as_ref().ok()), seen) {
            (Next::Done(summary), _) => return Err(End::Done(summary)),
            (Next::GiveUp(why), _) => return Err(End::GaveUp(why)),
            (Next::Act(step), Ok(seen)) => return Ok((step, Some(seen))),
            // Opening needs no window, so it can come first.
            (Next::Act(step), Err(_)) if matches!(step.action, Action::Open(_)) => {
                return Ok((step, None));
            }
            (Next::LookAgain(why), Ok(_)) => (why, limits.patience),
            (Next::WaitUpTo(limit, why), _) => (why, limit),
            (Next::Act(_) | Next::LookAgain(_), Err(why)) => (why, limits.patience),
        };
        let (missing, patience) = missing;
        if since.elapsed() >= patience {
            return Err(End::GaveUp(missing));
        }
        thread::sleep(PAUSE);
    }
}

fn perform(
    gate: &mut Gate,
    world: &mut impl World,
    step: &Step,
    seen: Option<&UiSnapshot>,
) -> Result<Happened, No> {
    let (response, now) = (ResponseState::Complete, Instant::now());
    let verdict = match (&step.action, seen) {
        (Action::Open(what), _) => gate.review_open(what.clone(), response, now),
        (action, Some(seen)) => {
            let proposal = Proposal {
                snapshot: seen.id,
                action: action.clone(),
            };
            gate.review(proposal, seen, response, now)
        }
        (_, None) => Verdict::Refused("the window cannot be read"),
    };
    let allowed = match verdict {
        Verdict::Allowed(action) => action,
        Verdict::NeedsApproval(pending) => world.ask(pending)?,
        Verdict::Refused(why) => return Ok(Happened::Refused(why)),
        Verdict::WaitForResponse => return Ok(Happened::Refused("the plan is not complete")),
    };
    Ok(match world.act(allowed, step, seen) {
        Ok(acted) => {
            let is_open = matches!(step.action, Action::Open(_));
            if let Some(app) = acted.opened.filter(|_| is_open) {
                gate.allow_opened(app);
            }
            Happened::Performed(acted.outcome)
        }
        Err(slip) => Happened::Failed(slip),
    })
}
