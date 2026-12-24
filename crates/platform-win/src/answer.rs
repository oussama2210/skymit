//! Decides what a press on the box means. Has no Windows calls, so every case
//! can be tested.

use std::time::{Duration, Instant};

use skymitt_core::ConfirmedBy;

/// A yes counts only after the user had time to see what it is for. Otherwise
/// a click that was already on its way could approve something.
const ARM_AFTER: Duration = Duration::from_millis(700);

/// Where the user can press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    /// Shows the next part of a long text, and means yes only on the last one.
    Yes,
    No,
    /// Ends the whole task.
    Stop,
    /// Closes a message.
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heard {
    NextPage,
    Yes(ConfirmedBy),
    No,
    Stop,
    Close,
}

/// Follows the presses on one box.
#[derive(Debug)]
pub(crate) struct Presses {
    pages: usize,
    page: usize,
    shown: Instant,
    down: Option<Spot>,
}

impl Presses {
    pub(crate) fn new(pages: usize, now: Instant) -> Self {
        Self {
            pages,
            page: 0,
            shown: now,
            down: None,
        }
    }

    pub(crate) fn page(&self) -> usize {
        self.page
    }

    pub(crate) fn is_last_page(&self) -> bool {
        self.page + 1 >= self.pages
    }

    pub(crate) fn is_armed(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.shown) >= ARM_AFTER
    }

    /// `is_real` is false if a program sent the click and not a person.
    pub(crate) fn mouse_down(&mut self, spot: Option<Spot>, is_real: bool, now: Instant) {
        self.down = spot.filter(|spot| *spot != Spot::Yes || (is_real && self.is_armed(now)));
    }

    /// A press counts only if it began and ended on the same button.
    pub(crate) fn mouse_up(
        &mut self,
        spot: Option<Spot>,
        is_real: bool,
        now: Instant,
    ) -> Option<Heard> {
        let spot = self.down.take().filter(|down| spot == Some(*down))?;
        match spot {
            Spot::Yes if is_real => self.yes(ConfirmedBy::Click, now),
            Spot::Yes => None,
            Spot::No => Some(Heard::No),
            Spot::Stop => Some(Heard::Stop),
            Spot::Close => Some(Heard::Close),
        }
    }

    pub(crate) fn yes(&mut self, by: ConfirmedBy, now: Instant) -> Option<Heard> {
        if !self.is_armed(now) {
            return None;
        }
        if self.is_last_page() {
            return Some(Heard::Yes(by));
        }
        self.page += 1;
        self.shown = now;
        Some(Heard::NextPage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConfirmedBy::{Click, KeyPress};

    fn click(presses: &mut Presses, spot: Spot, is_real: bool, now: Instant) -> Option<Heard> {
        presses.mouse_down(Some(spot), is_real, now);
        presses.mouse_up(Some(spot), is_real, now)
    }

    #[test]
    fn a_yes_that_comes_too_early_does_not_count() {
        let start = Instant::now();
        let mut p = Presses::new(1, start);
        assert_eq!(click(&mut p, Spot::Yes, true, start), None);
        assert_eq!(p.yes(KeyPress, start), None);
        // Pressed early and held until it would count.
        p.mouse_down(Some(Spot::Yes), true, start);
        let later = start + ARM_AFTER;
        assert_eq!(p.mouse_up(Some(Spot::Yes), true, later), None);
        let yes = Some(Heard::Yes(Click));
        assert_eq!(click(&mut p, Spot::Yes, true, later), yes);
    }

    #[test]
    fn a_program_can_say_no_but_not_yes() {
        let start = Instant::now();
        let later = start + ARM_AFTER;
        let mut p = Presses::new(1, start);
        assert_eq!(click(&mut p, Spot::Yes, false, later), None);
        p.mouse_down(Some(Spot::Yes), true, later);
        assert_eq!(p.mouse_up(Some(Spot::Yes), false, later), None);
        assert_eq!(click(&mut p, Spot::No, false, start), Some(Heard::No));
        assert_eq!(click(&mut p, Spot::Stop, false, start), Some(Heard::Stop));
    }

    #[test]
    fn yes_needs_the_whole_text_to_have_been_shown() {
        let mut now = Instant::now();
        let mut p = Presses::new(3, now);
        for page in 1..3 {
            now += ARM_AFTER;
            let heard = click(&mut p, Spot::Yes, true, now);
            assert_eq!((heard, p.page()), (Some(Heard::NextPage), page));
            assert_eq!(click(&mut p, Spot::Yes, true, now), None, "double click");
        }
        now += ARM_AFTER;
        assert_eq!(p.yes(KeyPress, now), Some(Heard::Yes(KeyPress)));
    }

    #[test]
    fn a_press_must_begin_and_end_on_the_same_button() {
        let start = Instant::now();
        let now = start + ARM_AFTER;
        let mut p = Presses::new(1, start);
        for (from, to) in [
            (Some(Spot::No), Some(Spot::Yes)),
            (None, Some(Spot::Yes)),
            (Some(Spot::Yes), None),
        ] {
            p.mouse_down(from, true, now);
            assert_eq!(p.mouse_up(to, true, now), None);
        }
        assert_eq!(p.mouse_up(Some(Spot::Yes), true, now), None, "no press");
    }
}
