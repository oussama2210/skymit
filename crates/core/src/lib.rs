//! Types, the authorisation gate and the stop token. No OS calls and no I/O.
//!
//! The path from the model to the mouse is one way:
//! `Proposal` -> [`Gate::review`] -> [`AuthorizedAction`] -> [`InputSink`].
//! Only the gate can make an [`AuthorizedAction`], so skipping it does not compile.

mod action;
mod apps;
mod chat;
mod floor;
mod gate;
mod prompt;
mod risk;
mod stop;
mod text;
mod ui;
mod verify;
mod web;

pub use action::{
    Action, Beat, Button, Click, Direction, Key, KeyCombo, Modifiers, Open, Play, Proposal, Sight,
    Spot,
};
pub use apps::{Fit, InstalledApp, OpenWindow, find_apps};
pub use chat::ChatLink;
pub use gate::{
    APPROVAL_WINDOW, ActionInProgress, AuthorizedAction, ConfirmedBy, Gate, InputSink, NotLive,
    PendingApproval, ResponseState, START_WINDOW, Verdict,
};
pub use prompt::{Detail, Prompt};
pub use risk::{Assessment, Risk, RiskClassifier};
pub use stop::{Run, StopToken};
pub use text::PrivateText;
pub use ui::{
    AppId, Apps, Element, ElementId, ElementState, Integrity, Mark, Role, Scope, ScreenPoint,
    ScreenRect, SnapshotId, UiSnapshot, UiTree, View, WindowInfo,
};
pub use verify::{Evidence, Expected, Outcome, TargetNow, is_arriving, judge, may_still_show};
pub use web::WebAddress;
