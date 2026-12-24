//! Reads the window in front while the user still speaks. A model that
//! hears the user then knows it before its first step.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::task::Poll;
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{Apps, Scope, UiSnapshot, UiTree};
use skymitt_platform_win::UiReader;

/// The sound waits so long at most, and a sentence takes longer than this.
const LIMIT: Duration = Duration::from_secs(1);
/// Some windows are never complete, such as a long chat. Then a part is better
/// than nothing, and the text says that it is only a part.
const PATIENCE: Duration = Duration::from_millis(600);
const PAUSE: Duration = Duration::from_millis(50);

/// Outside of a task, so the user can go on using the computer.
#[derive(Default)]
pub struct Ahead {
    reading: Option<(Instant, Receiver<Option<UiSnapshot>>)>,
    is_over: bool,
}

impl Ahead {
    /// Begins to read, unless it did already.
    pub fn begin(&mut self, allowed: &Apps) {
        if self.reading.is_none() {
            let allowed = allowed.clone();
            self.begin_with(move || read(&allowed));
        }
    }

    fn begin_with(&mut self, read: impl FnOnce() -> Option<UiSnapshot> + Send + 'static) {
        let (sender, seen) = mpsc::channel();
        self.reading = Some((Instant::now(), seen));
        // Fails only if it took too long and nobody waits any more.
        thread::spawn(move || sender.send(read()));
    }

    /// The window, only once. Pending as long as it is worth waiting for.
    pub fn take(&mut self) -> Poll<Option<UiSnapshot>> {
        let Some((begin, seen)) = self.reading.as_ref().filter(|_| !self.is_over) else {
            return Poll::Ready(None);
        };
        let seen = match seen.try_recv() {
            Err(TryRecvError::Empty) if begin.elapsed() < LIMIT => return Poll::Pending,
            seen => seen.ok().flatten(),
        };
        self.is_over = true;
        Poll::Ready(seen)
    }
}

fn read(allowed: &Apps) -> Option<UiSnapshot> {
    let begin = Instant::now();
    let reader = UiReader::start();
    let mut part = None;
    while begin.elapsed() < PATIENCE {
        match reader.snapshot(Scope::Active, allowed) {
            Ok(seen) if !seen.truncated => return Some(seen),
            Ok(seen) => part = Some(seen),
            Err(_) => {}
        }
        thread::sleep(PAUSE);
    }
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints only numbers, nothing of what is in the window.
    #[test]
    #[ignore = "reads the window in front for three seconds"]
    fn how_long_the_window_in_front_takes() {
        let begin = Instant::now();
        let reader = UiReader::start();
        while begin.elapsed() < LIMIT * 3 {
            let start = Instant::now();
            let seen = reader.snapshot(Scope::Active, &Apps::Every);
            let seen = seen.map(|seen| (seen.elements.len(), seen.truncated));
            println!(
                "{:?} after {:?}: {seen:?}",
                start.elapsed(),
                begin.elapsed()
            );
            thread::sleep(PAUSE);
        }
    }

    #[test]
    fn it_is_waited_for_but_not_for_ever() {
        let mut ahead = Ahead::default();
        assert!(matches!(ahead.take(), Poll::Ready(None)), "nobody speaks");
        ahead.begin_with(|| {
            thread::sleep(LIMIT * 2);
            None
        });
        let begin = Instant::now();
        assert!(ahead.take().is_pending());
        while ahead.take().is_pending() {
            thread::sleep(PAUSE);
        }
        assert!(begin.elapsed() < LIMIT + LIMIT / 2);
        ahead.begin(&Apps::Only(Vec::new()));
        assert!(matches!(ahead.take(), Poll::Ready(None)), "only once");
    }
}
