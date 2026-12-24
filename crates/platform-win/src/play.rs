//! Sequences of keys and mouse buttons, and reflexes. They run without the AI,
//! which would need seconds for each step.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{ActionInProgress, Play, ScreenRect, Sight};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOUSE_EVENT_FLAGS, VIRTUAL_KEY};

use crate::act::{self, Stage};
use crate::events::{self, Event};
use crate::executor::{ActError, Problem};
use crate::inject::Sent;
use crate::picture::copy_screen;
use crate::{Executor, window};

/// How often the mouse moves and a stop is looked for.
const TICK: Duration = Duration::from_millis(5);
/// So that a program notices a key that is pressed twice.
const GAP: Duration = Duration::from_millis(25);
/// How long to wait between two checks of the focus and the target.
const CHECK_PAUSE: Duration = Duration::from_millis(150);
/// Without a good check for so long, nothing is pressed any more.
const CHECK_LIMIT: Duration = Duration::from_secs(1);
/// A shorter sequence needs only the check before it.
const SHORT: Duration = Duration::from_millis(150);
/// Larger areas are looked at in a smaller picture, which is faster.
const LONGEST_SIDE: u32 = 320;
/// How different two parts of a colour can be and still count as the same.
const TOLERANCE: u8 = 32;
/// So much of a part must look different from the rest, in hundredths, before
/// something is in it. The line of the ground and some dust are less.
const FILLED: usize = 5;

pub(crate) struct Watch {
    pub area: ScreenRect,
    pub when: Sight,
    pub time: Duration,
    pub once: bool,
}

struct Beat {
    keys: Vec<VIRTUAL_KEY>,
    /// Presses and releases the button.
    button: Option<(MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS)>,
    turn: (i32, i32),
    time: Duration,
}

/// Everything that is needed while playing.
struct Player<'a> {
    executor: &'a Executor,
    action: &'a ActionInProgress,
    stage: Stage,
    /// Puts the mouse where the button is pressed.
    place: Option<Event>,
    beats: Vec<Beat>,
    /// When the focus and the target were right for the last time.
    checked: Mutex<Result<Instant, ActError>>,
    is_over: AtomicBool,
}

impl Executor {
    /// Plays once, or whenever `watch` sees something.
    pub(crate) fn play(
        &self,
        action: &Arc<ActionInProgress>,
        play: Play,
        watch: Option<&Watch>,
    ) -> Result<(), ActError> {
        let play = Arc::new(play);
        let check = |is_first| {
            let play = play.clone();
            self.ask(action, move |session, action, _, _| {
                act::check_play(session, action, &play, is_first)
            })
        };
        let stage = check(true)?;
        let place = match &play.at {
            Some(spot) => Some(
                events::place(spot.point.x, spot.point.y, &stage.desktop)
                    .ok_or(Problem::Covered)?,
            ),
            None => None,
        };
        let beats: Option<Vec<_>> = play
            .beats
            .iter()
            .map(|beat| {
                Some(Beat {
                    keys: events::held_keys(beat.modifiers, &beat.keys)?,
                    button: beat
                        .button
                        .map(|button| events::button_flags(button, &stage.desktop)),
                    turn: beat.turn,
                    time: beat.time,
                })
            })
            .collect();
        let beats = beats.ok_or(Problem::Unsupported)?;
        let time: Duration = beats.iter().map(|beat| beat.time).sum();
        let player = Player {
            executor: self,
            action,
            stage,
            place,
            beats,
            checked: Mutex::new(Ok(Instant::now())),
            is_over: AtomicBool::new(false),
        };
        if watch.is_none() && time <= SHORT {
            return player.run(None);
        }
        thread::scope(|scope| {
            scope.spawn(|| player.keep_checking(|| check(false).map(|_| ())));
            let result = player.run(watch);
            player.is_over.store(true, Ordering::SeqCst);
            result
        })
    }
}

impl Player<'_> {
    /// Runs next to the sequence, so that it never has to wait for a slow app.
    fn keep_checking(&self, check: impl Fn() -> Result<(), ActError>) {
        while !self.is_over.load(Ordering::SeqCst) {
            let result = check();
            let is_slow = matches!(&result, Err(error) if error.problem == Problem::NoAnswer);
            if !is_slow {
                let is_wrong = result.is_err();
                *self.checked.lock().unwrap_or_else(PoisonError::into_inner) =
                    result.map(|()| Instant::now());
                if is_wrong {
                    return;
                }
            }
            let next = Instant::now() + CHECK_PAUSE;
            while Instant::now() < next && !self.is_over.load(Ordering::SeqCst) {
                thread::sleep(TICK);
            }
        }
    }

    fn run(&self, watch: Option<&Watch>) -> Result<(), ActError> {
        let result = match watch {
            Some(watch) => self.react(watch),
            None => self.beats(),
        };
        self.executor.watch.release_all();
        result
    }

    fn react(&self, watch: &Watch) -> Result<(), ActError> {
        let end = Instant::now() + watch.time;
        let mut last = Sample::take(watch.area)?;
        let mut has_acted = false;
        while Instant::now() < end {
            self.may_go_on().map_err(|error| ActError {
                may_have_acted: has_acted,
                ..error
            })?;
            let now = Sample::take(watch.area)?;
            let is_time = match watch.when {
                Sight::Changes => now.differs_from(&last),
                Sight::Shows(colour) => now.shows(colour),
                Sight::Loses(colour) => !now.shows(colour),
                Sight::Fills => now.is_filled(),
            };
            if !is_time {
                thread::sleep(Duration::from_millis(1));
                continue;
            }
            has_acted = true;
            self.beats()?;
            self.executor.watch.release_all();
            if watch.once {
                return Ok(());
            }
            last = Sample::take(watch.area)?;
        }
        if has_acted {
            Ok(())
        } else {
            // Trying the same again would only wait again.
            Err(Problem::NeverCame.maybe_done())
        }
    }

    fn beats(&self) -> Result<(), ActError> {
        let mut last: Option<&Beat> = None;
        for beat in &self.beats {
            self.may_go_on().map_err(|error| ActError {
                may_have_acted: last.is_some() || error.may_have_acted,
                ..error
            })?;
            self.beat(last, beat)
                .map_err(|error| error.problem.maybe_done())?;
            last = Some(beat);
        }
        Ok(())
    }

    fn beat(&self, last: Option<&Beat>, beat: &Beat) -> Result<(), ActError> {
        let injector = self.executor.watch.injector();
        let (mut held, mut button) =
            last.map_or((&[][..], None), |last| (&last.keys[..], last.button));
        // Two equal beats press twice. Otherwise a key that is in both stays
        // down, such as walking on while jumping.
        if last.is_some() && held == beat.keys && button == beat.button {
            injector.release_all();
            (held, button) = (&[], None);
            thread::sleep(GAP);
            self.may_go_on()?;
        }
        if button != beat.button {
            injector.release_button();
        }
        for vk in held.iter().rev().filter(|vk| !beat.keys.contains(vk)) {
            injector.key(*vk, false);
        }
        for vk in beat.keys.iter().filter(|vk| !held.contains(vk)) {
            if !injector.key(*vk, true) {
                return Err(Problem::Blocked.into());
            }
        }
        if let Some((down, up)) = beat.button.filter(|_| button != beat.button) {
            match self.place {
                Some(place) => self.send(place)?,
                // It must still belong to the game.
                None if window::hidden_pointer().is_none() => {
                    return Err(Problem::PointerFree.into());
                }
                None => {}
            }
            if !injector.press_button(down, up) {
                return Err(Problem::Blocked.into());
            }
        }
        self.wait_and_turn(beat)
    }

    fn wait_and_turn(&self, beat: &Beat) -> Result<(), ActError> {
        let start = Instant::now();
        let mut turned = (0, 0);
        loop {
            let part = (start.elapsed().as_secs_f64() / beat.time.as_secs_f64()).min(1.0);
            let now = (
                (f64::from(beat.turn.0) * part).round() as i32,
                (f64::from(beat.turn.1) * part).round() as i32,
            );
            if now != turned {
                self.send(events::turn(now.0 - turned.0, now.1 - turned.1))?;
                turned = now;
            }
            if part >= 1.0 {
                return Ok(());
            }
            thread::sleep(TICK.min(beat.time.saturating_sub(start.elapsed())));
            self.may_go_on()?;
        }
    }

    fn send(&self, event: Event) -> Result<(), ActError> {
        match self.executor.watch.injector().batch(&[event]) {
            Sent::All => Ok(()),
            Sent::Nothing | Sent::Part => Err(Problem::Blocked.into()),
        }
    }

    /// Quick enough to ask before every single event.
    fn may_go_on(&self) -> Result<(), ActError> {
        self.action.next_batch()?;
        if self.executor.watch.is_paused() {
            return Err(Problem::Asking.into());
        }
        if !self.stage.is_in_front() {
            return Err(Problem::FocusMoved.into());
        }
        let checked = *self.checked.lock().unwrap_or_else(PoisonError::into_inner);
        if checked?.elapsed() > CHECK_LIMIT {
            return Err(Problem::NoAnswer.into());
        }
        Ok(())
    }
}

/// A small picture of the area that is watched. It is never kept or sent.
struct Sample(Vec<u8>);

impl Sample {
    fn take(area: ScreenRect) -> Result<Self, ActError> {
        let longest = area.width.max(area.height).max(1);
        let size = |side: u32| {
            if longest <= LONGEST_SIDE {
                side
            } else {
                (side * LONGEST_SIDE / longest).max(1)
            }
        };
        copy_screen(area, size(area.width), size(area.height))
            .map(Self)
            .map_err(|_| Problem::Unsupported.maybe_done())
    }

    fn pixels(&self) -> &[[u8; 4]] {
        self.0.as_chunks::<4>().0
    }

    /// A few pixels can be noise, or a cursor that blinks.
    fn enough(&self) -> usize {
        (self.pixels().len() / 100).max(3)
    }

    fn differs_from(&self, other: &Self) -> bool {
        let pairs = self.pixels().iter().zip(other.pixels());
        pairs.filter(|(a, b)| !is_like(a, b)).count() >= self.enough()
    }

    fn shows(&self, [red, green, blue]: [u8; 3]) -> bool {
        let wanted = [blue, green, red, 0];
        let same = self.pixels().iter().filter(|pixel| is_like(pixel, &wanted));
        same.count() >= self.enough()
    }

    /// Whether something is in front of the background, which is the most
    /// frequent colour. So nothing has to be known about the time before, and a
    /// game may turn from day to night.
    fn is_filled(&self) -> bool {
        // Similar colours count together.
        let kind = |p: &[u8; 4]| [p[0] / 16, p[1] / 16, p[2] / 16];
        let mut counts = HashMap::new();
        for pixel in self.pixels() {
            counts.entry(kind(pixel)).or_insert((0, pixel)).0 += 1;
        }
        let Some((_, ground)) = counts.values().max_by_key(|(count, _)| count) else {
            return false;
        };
        let other = self.pixels().iter().filter(|p| !is_like(p, ground)).count();
        other >= (self.pixels().len() * FILLED / 100).max(3)
    }
}

fn is_like(a: &[u8; 4], b: &[u8; 4]) -> bool {
    a[..3]
        .iter()
        .zip(&b[..3])
        .all(|(a, b)| a.abs_diff(*b) <= TOLERANCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sees_colours_and_changes_but_no_noise() {
        let empty = Sample([250, 250, 250, 0].repeat(400));
        let mut noisy = Sample(empty.0.clone());
        noisy.0[0] = 0;
        noisy.0[40] = 230;
        assert!(!noisy.differs_from(&empty));

        // Four pixels of a dark red, which is stored as blue, green, red.
        let mut tree = Sample(empty.0.clone());
        for pixel in 0..4 {
            tree.0[pixel * 4..][..3].copy_from_slice(&[10, 20, 200]);
        }
        assert!(tree.differs_from(&empty));
        assert!(tree.shows([210, 0, 0]));
        assert!(!tree.shows([0, 0, 210]));
        assert!(!empty.shows([210, 0, 0]));
        assert!(empty.shows([255, 255, 255]));
    }

    #[test]
    fn it_sees_that_something_comes_in_by_day_and_by_night() {
        for (ground, thing) in [(247, 83), (8, 172)] {
            let mut part = Sample([ground, ground, ground, 0].repeat(40 * 60));
            assert!(!part.is_filled(), "it is empty");
            let paint = |part: &mut Sample, rows: std::ops::Range<usize>, columns: usize| {
                for row in rows {
                    for column in 0..columns {
                        part.0[(row * 60 + column) * 4..][..3].copy_from_slice(&[thing; 3]);
                    }
                }
            };
            paint(&mut part, 39..40, 60);
            assert!(!part.is_filled(), "only the line of the ground");
            paint(&mut part, 5..40, 8);
            assert!(part.is_filled(), "an obstacle comes in");
        }
        assert!(!Sample(Vec::new()).is_filled());
    }
}
