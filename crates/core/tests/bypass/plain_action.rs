//! Hands the input sink an action that the gate has not seen.
use skymitt_core::{Action, InputSink};

fn run<S: InputSink>(sink: &S, action: Action) {
    let _ = sink.execute(action);
}

fn main() {}
