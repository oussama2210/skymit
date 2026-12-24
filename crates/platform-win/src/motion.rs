//! How the agent's pointer moves. Only maths, so that it can be tested.

use std::time::{Duration, Instant};

/// The dots behind the pointer: how many, and how far apart in time.
const DOTS: u32 = 9;
const DOT: Duration = Duration::from_millis(18);
/// How far the path rises above a straight line.
const RISE: f32 = 0.22;
const MAX_RISE: f32 = 110.0;
const MAX_LEAN: f32 = 20.0;

/// Physical pixels on the virtual desktop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    pub x: f32,
    pub y: f32,
}

/// A dot of the tail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Dot {
    pub place: Point,
    /// 1 for the newest, and less for the older ones.
    pub strength: f32,
}

/// One move along an arc that always goes over the top. It starts and ends
/// gently.
#[derive(Debug, Clone)]
pub(crate) struct Flight {
    from: Point,
    bend: Point,
    to: Point,
    start: Instant,
    time: Duration,
}

impl Flight {
    pub(crate) fn new(from: Point, to: Point, time: Duration, start: Instant) -> Self {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let distance = dx.hypot(dy).max(1.0);
        let side = if dx < 0.0 { -1.0 } else { 1.0 };
        let rise = (distance * RISE).min(MAX_RISE) * side;
        Self {
            from,
            bend: Point {
                x: from.x + dx / 2.0 + dy / distance * rise,
                y: from.y + dy / 2.0 - dx / distance * rise,
            },
            to,
            start,
            time,
        }
    }

    pub(crate) fn head(&self, now: Instant) -> Point {
        self.at(ease(self.progress(now)))
    }

    /// Where the pointer was a moment ago, oldest first. It does not depend on
    /// how many pictures were drawn.
    pub(crate) fn tail(&self, now: Instant) -> Vec<Dot> {
        let head = self.head(now);
        (1..=DOTS)
            .rev()
            .filter_map(|age| {
                let then = now.checked_sub(DOT * age).filter(|at| *at > self.start)?;
                let place = self.head(then);
                (place != head).then_some(Dot {
                    place,
                    strength: 1.0 - (age - 1) as f32 / DOTS as f32,
                })
            })
            .collect()
    }

    /// Degrees. The pointer leans into the move and is straight at both ends.
    pub(crate) fn lean(&self, now: Instant) -> f32 {
        let (dx, dy) = (self.to.x - self.from.x, self.to.y - self.from.y);
        let sideways = dx / dx.hypot(dy).max(1.0);
        sideways * MAX_LEAN * (std::f32::consts::PI * self.progress(now)).sin()
    }

    pub(crate) fn has_arrived(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.time
    }

    /// Whether the tail has arrived too.
    pub(crate) fn is_over(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.time + DOT * DOTS
    }

    fn progress(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.start).as_secs_f32();
        (passed / self.time.as_secs_f32().max(0.001)).min(1.0)
    }

    fn at(&self, t: f32) -> Point {
        let (a, b, c) = ((1.0 - t).powi(2), 2.0 * (1.0 - t) * t, t * t);
        Point {
            x: a * self.from.x + b * self.bend.x + c * self.to.x,
            y: a * self.from.y + b * self.bend.y + c * self.to.y,
        }
    }
}

fn ease(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t.powi(3)
    } else {
        1.0 - (2.0 - 2.0 * t).powi(3) / 2.0
    }
}

/// Goes from 0 to 1 and back, gently, taking `period` seconds each way.
pub(crate) fn sway(seconds: f32, period: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * seconds / period).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: Duration = Duration::from_millis(180);

    fn flight(start: Instant) -> Flight {
        let from = Point { x: -900.0, y: 20.0 };
        Flight::new(from, Point { x: 700.0, y: 500.0 }, TIME, start)
    }

    #[test]
    fn it_starts_and_ends_exactly_at_the_right_places() {
        let start = Instant::now();
        let flight = flight(start);
        assert_eq!(flight.head(start), Point { x: -900.0, y: 20.0 });
        let end = Point { x: 700.0, y: 500.0 };
        assert_eq!(flight.head(start + TIME), end);
        assert_eq!(flight.head(start + TIME * 9), end, "it stays there");
        assert!(flight.lean(start).abs() < 0.01);
        assert!(flight.lean(start + TIME).abs() < 0.01);
    }

    #[test]
    fn it_never_goes_back_and_is_gentle_at_both_ends() {
        let start = Instant::now();
        let flight = flight(start);
        let x: Vec<f32> = (0..=18)
            .map(|i| flight.head(start + TIME * i / 18).x)
            .collect();
        assert!(x.windows(2).all(|pair| pair[1] >= pair[0]));
        let middle = x[10] - x[9];
        assert!(middle > 5.0 * (x[1] - x[0]) && middle > 5.0 * (x[18] - x[17]));
    }

    #[test]
    fn it_always_goes_over_the_top() {
        let start = Instant::now();
        let left = Point { x: 0.0, y: 400.0 };
        let right = Point { x: 900.0, y: 400.0 };
        for (from, to) in [(left, right), (right, left)] {
            let middle = Flight::new(from, to, TIME, start).head(start + TIME / 2);
            assert!(middle.y < 360.0, "{middle:?}");
        }
    }

    #[test]
    fn the_tail_follows_and_then_goes_away() {
        let start = Instant::now();
        let flight = flight(start);
        assert!(flight.tail(start).is_empty());
        let middle = start + TIME / 2;
        let tail = flight.tail(middle);
        assert!(tail.is_sorted_by(|a, b| a.place.x < b.place.x && a.strength < b.strength));
        assert!(tail.last().expect("dots").place.x < flight.head(middle).x);
        assert!(!flight.is_over(start + TIME), "the tail is still coming");
        let end = start + TIME + DOT * DOTS;
        assert!(flight.is_over(end) && flight.tail(end).is_empty());
    }

    #[test]
    fn a_move_to_the_same_place_is_harmless() {
        let start = Instant::now();
        let here = Point { x: 5.0, y: 5.0 };
        let flight = Flight::new(here, here, TIME, start);
        assert_eq!(flight.head(start + TIME / 2), here);
        assert!(flight.lean(start + TIME / 2).is_finite());
    }
}
