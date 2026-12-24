//! Uses one permission twice, by copying it or by starting it again.
use std::time::Instant;

use skymitt_core::AuthorizedAction;

fn copy(action: &AuthorizedAction) -> AuthorizedAction {
    action.clone()
}

fn twice(action: AuthorizedAction) {
    let _ = action.begin(Instant::now());
    let _ = action.begin(Instant::now());
}

fn main() {}
