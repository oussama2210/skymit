//! Reads or swaps the action inside a permission.
use skymitt_core::{Action, ActionInProgress, AuthorizedAction};

fn read(action: &AuthorizedAction) -> &Action {
    &action.grant.action
}

fn swap(running: &mut ActionInProgress, other: Action) {
    *running.next_batch().unwrap() = other;
}

fn main() {}
