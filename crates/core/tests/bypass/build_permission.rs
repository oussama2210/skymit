//! Builds a permission by hand.
use skymitt_core::{ActionInProgress, AuthorizedAction};

fn authorized() -> AuthorizedAction {
    AuthorizedAction {
        start_before: std::time::Instant::now(),
    }
}

fn started() -> ActionInProgress {
    ActionInProgress {}
}

fn main() {}
