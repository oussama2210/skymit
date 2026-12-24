//! Decides what the user's own input means. Has no Windows calls, so every case
//! can be tested without touching the keyboard.

use std::sync::Arc;
use std::time::Instant;

use skymitt_core::StopToken;

use crate::pause::Pause;

pub(crate) const VK_C: u32 = 0x43;
const VK_Y: u32 = 0x59;
const VK_ESCAPE: u32 = 0x1B;
const VK_CONTROL: u32 = 0x11;
const VK_LCONTROL: u32 = 0xA2;
const VK_RCONTROL: u32 = 0xA3;

/// A hand resting on the mouse moves it a little. This much is ignored.
const MOVE_TOLERANCE: u32 = 20;
/// Small movements further apart than this are not added together.
const MOVE_WINDOW_MS: u32 = 500;

/// The modifiers held just before the event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub ctrl: bool,
    pub shift: bool,
    /// Alt or a Windows key.
    pub other: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fate {
    /// Let the app have it.
    Pass,
    /// Hide it from every app.
    Swallow,
}

/// Any input from the user ends the task. Ctrl+C is also hidden from the app in
/// front, so that stopping the agent does not copy or interrupt anything.
#[derive(Debug)]
pub(crate) struct Filter {
    token: StopToken,
    /// Pressing Ctrl ended the task, so a C that follows belongs to the stop.
    ctrl_ended_run: bool,
    /// A swallowed C is still held. Its repeats and release are hidden too.
    swallowing_c: bool,
    /// The same for a key that answered a question.
    swallowing_answer: Option<u32>,
    pause: Arc<Pause>,
    cursor: Option<(i32, i32)>,
    travelled: u32,
    moved_at: u32,
}

impl Filter {
    pub(crate) fn new(token: StopToken, pause: Arc<Pause>) -> Self {
        Self {
            token,
            ctrl_ended_run: false,
            swallowing_c: false,
            swallowing_answer: None,
            pause,
            cursor: None,
            travelled: 0,
            moved_at: 0,
        }
    }

    /// `is_real` is false if a program sent the key and not a person.
    pub(crate) fn key(&mut self, vk: u32, down: bool, held: Held, is_real: bool) -> Fate {
        if self.swallowing_answer == Some(vk) {
            if !down {
                self.swallowing_answer = None;
            }
            return Fate::Swallow;
        }
        if down && self.pause.is_asking() {
            return self.pressed_while_asked(vk, held, is_real);
        }
        if down && self.pause.is_open() {
            // The agent rests, and the keys belong to the user.
            return match vk {
                VK_C if held.ctrl || self.swallowing_c => self.c_pressed(held),
                _ => Fate::Pass,
            };
        }
        match (vk, down) {
            (VK_C, true) => return self.c_pressed(held),
            (VK_C, false) if std::mem::take(&mut self.swallowing_c) => return Fate::Swallow,
            (VK_CONTROL | VK_LCONTROL | VK_RCONTROL, true) => {
                let ended = self.token.stop();
                // While Ctrl is held it repeats. Only a fresh press resets this.
                self.ctrl_ended_run = ended || (held.ctrl && self.ctrl_ended_run);
            }
            (VK_CONTROL | VK_LCONTROL | VK_RCONTROL, false) => self.ctrl_ended_run = false,
            (_, true) => {
                self.token.stop();
            }
            // Releases are ignored: the Enter that started the task comes up
            // after the task has begun.
            (_, false) => {}
        }
        Fate::Pass
    }

    /// The user may type and click while a question is open. Only Ctrl+C stops.
    fn pressed_while_asked(&mut self, vk: u32, held: Held, is_real: bool) -> Fate {
        let is_plain = !held.ctrl && !held.shift && !held.other;
        match vk {
            VK_C if held.ctrl || self.swallowing_c => return self.c_pressed(held),
            VK_Y if held.ctrl && held.shift && !held.other && is_real => self.pause.press_yes(),
            VK_ESCAPE if is_plain => self.pause.press_no(),
            _ => return Fate::Pass,
        }
        // The app in front must not get the answer.
        self.swallowing_answer = Some(vk);
        Fate::Swallow
    }

    fn c_pressed(&mut self, held: Held) -> Fate {
        let ended = self.token.stop();
        let is_ctrl_c = held.ctrl && !held.shift && !held.other;
        if self.swallowing_c || (is_ctrl_c && (ended || self.ctrl_ended_run)) {
            self.swallowing_c = true;
            // A second Ctrl+C is an ordinary copy, even if Ctrl stayed down.
            self.ctrl_ended_run = false;
            Fate::Swallow
        } else {
            Fate::Pass
        }
    }

    /// A mouse button was pressed or the wheel was turned.
    pub(crate) fn mouse_used(&mut self) {
        self.pause.note_hand(Instant::now());
        if !self.pause.is_open() {
            self.token.stop();
        }
    }

    pub(crate) fn mouse_moved(&mut self, to: (i32, i32), time_ms: u32, now: Instant) {
        let from = self.cursor.replace(to).unwrap_or(to);
        if from != to {
            self.pause.note_hand(now);
        }
        if !self.token.is_working()
            || self.pause.may_move(now)
            || time_ms.wrapping_sub(self.moved_at) > MOVE_WINDOW_MS
        {
            self.travelled = 0;
        }
        self.moved_at = time_ms;
        self.travelled = self
            .travelled
            .saturating_add(from.0.abs_diff(to.0))
            .saturating_add(from.1.abs_diff(to.1));
        if self.travelled > MOVE_TOLERANCE && !self.pause.may_move(now) {
            self.token.stop();
        }
    }

    /// The agent moved the mouse, so the user's next move is measured from here.
    pub(crate) fn own_mouse_move(&mut self, to: (i32, i32)) {
        self.cursor = Some(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Fate::{Pass, Swallow};

    const NONE: Held = Held {
        ctrl: false,
        shift: false,
        other: false,
    };
    const CTRL: Held = Held {
        ctrl: true,
        shift: false,
        other: false,
    };

    fn idle() -> (StopToken, Filter) {
        let token = StopToken::new();
        (token.clone(), Filter::new(token, Arc::new(Pause::new())))
    }

    fn press_ctrl(f: &mut Filter) {
        assert_eq!(f.key(VK_LCONTROL, true, NONE, true), Pass);
    }

    #[test]
    fn ctrl_c_is_plain_copy_while_idle() {
        let (_, mut f) = idle();
        press_ctrl(&mut f);
        assert_eq!(f.key(VK_C, true, CTRL, true), Pass);
        assert_eq!(f.key(VK_C, false, CTRL, true), Pass);
        assert_eq!(f.key(VK_LCONTROL, false, CTRL, true), Pass);
    }

    #[test]
    fn ctrl_c_stops_and_is_hidden_with_its_repeats() {
        let (token, mut f) = idle();
        let run = token.begin_run().expect("idle");
        press_ctrl(&mut f);
        assert!(!run.is_live(), "Ctrl alone already stops");
        assert_eq!(f.key(VK_LCONTROL, true, CTRL, true), Pass, "Ctrl repeats");
        assert_eq!(f.key(VK_C, true, CTRL, true), Swallow);
        assert_eq!(f.key(VK_C, true, CTRL, true), Swallow, "C repeats");
        assert_eq!(
            f.key(VK_LCONTROL, false, CTRL, true),
            Pass,
            "Ctrl released first"
        );
        assert_eq!(
            f.key(VK_C, true, NONE, true),
            Swallow,
            "C repeats without Ctrl"
        );
        assert_eq!(f.key(VK_C, false, NONE, true), Swallow);
        // Back to normal.
        assert_eq!(f.key(VK_C, true, NONE, true), Pass);
        assert_eq!(f.key(VK_C, false, NONE, true), Pass);
        press_ctrl(&mut f);
        assert_eq!(f.key(VK_C, true, CTRL, true), Pass);
    }

    #[test]
    fn the_second_c_copies_even_if_ctrl_stayed_down() {
        let (token, mut f) = idle();
        let _run = token.begin_run().expect("idle");
        press_ctrl(&mut f);
        assert_eq!(f.key(VK_C, true, CTRL, true), Swallow);
        assert_eq!(f.key(VK_C, false, CTRL, true), Swallow);
        assert_eq!(f.key(VK_C, true, CTRL, true), Pass);
    }

    #[test]
    fn ctrl_held_before_the_task_began_still_works() {
        let (token, mut f) = idle();
        press_ctrl(&mut f);
        let run = token.begin_run().expect("idle");
        assert_eq!(f.key(VK_C, true, CTRL, true), Swallow);
        assert!(!run.is_live());
    }

    #[test]
    fn a_missed_ctrl_release_does_not_eat_a_later_copy() {
        let (token, mut f) = idle();
        let _run = token.begin_run().expect("idle");
        press_ctrl(&mut f);
        // The release went to the lock screen. Later, an ordinary C and copy.
        assert_eq!(f.key(VK_C, true, NONE, true), Pass);
        assert_eq!(f.key(VK_C, false, NONE, true), Pass);
        press_ctrl(&mut f);
        assert_eq!(f.key(VK_C, true, CTRL, true), Pass);
    }

    #[test]
    fn other_shortcuts_with_c_stop_but_are_not_hidden() {
        let (token, mut f) = idle();
        let run = token.begin_run().expect("idle");
        let held = Held {
            ctrl: true,
            shift: false,
            other: true,
        };
        assert_eq!(f.key(VK_C, true, held, true), Pass);
        assert!(!run.is_live());
    }

    #[test]
    fn any_press_stops_but_a_release_does_not() {
        const VK_RETURN: u32 = 0x0D;
        let (token, mut f) = idle();
        let run = token.begin_run().expect("idle");
        assert_eq!(f.key(VK_RETURN, false, NONE, true), Pass);
        assert!(run.is_live(), "the Enter that started the task comes up");
        assert_eq!(f.key(VK_RETURN, true, NONE, true), Pass);
        assert!(!run.is_live());

        let run = token.begin_run().expect("idle");
        f.mouse_used();
        assert!(!run.is_live());
    }

    #[test]
    fn mouse_jitter_is_ignored_but_a_real_move_stops() {
        let (token, mut f) = idle();
        f.mouse_moved((0, 0), 0, Instant::now());
        f.mouse_moved((900, 0), 5, Instant::now());
        let run = token.begin_run().expect("idle");

        // Small moves, far apart in time, never add up.
        for i in 0..50 {
            f.mouse_moved((900 + i % 2 * 5, 0), 1_000 + i as u32 * 600, Instant::now());
        }
        assert!(run.is_live());

        // The agent's own jump does not count as a move by the user.
        f.own_mouse_move((-500, 300));
        f.mouse_moved((-498, 300), 40_000, Instant::now());
        assert!(run.is_live());

        for x in 0..30 {
            f.mouse_moved((-498 + x, 300), 40_010 + x as u32, Instant::now());
        }
        assert!(!run.is_live());
    }

    #[test]
    fn the_windows_clock_may_wrap_around() {
        let (token, mut f) = idle();
        f.mouse_moved((0, 0), u32::MAX - 5, Instant::now());
        let run = token.begin_run().expect("idle");
        f.mouse_moved((15, 0), u32::MAX - 2, Instant::now());
        f.mouse_moved((30, 0), 3, Instant::now());
        assert!(!run.is_live());
    }

    #[test]
    fn while_the_agent_rests_only_ctrl_c_stops() {
        let (token, pause, mut f) = asked();
        let _run = token.begin_run().expect("idle");
        let rest = crate::pause::Rest::begin(pause);
        for vk in [u32::from(b'A'), VK_C, VK_ESCAPE, VK_LCONTROL] {
            assert_eq!(f.key(vk, true, NONE, true), Pass);
        }
        f.mouse_used();
        f.mouse_moved((0, 0), 0, Instant::now());
        f.mouse_moved((900, 900), 5, Instant::now());
        assert!(token.is_working());
        assert_eq!(f.key(VK_C, true, CTRL, true), Swallow);
        assert!(!token.is_working());

        // Afterwards everything counts again.
        drop(rest);
        let _run = token.begin_run().expect("idle");
        f.key(u32::from(b'A'), true, NONE, true);
        assert!(!token.is_working());
    }

    fn asked() -> (StopToken, Arc<Pause>, Filter) {
        let (token, pause) = (StopToken::new(), Arc::new(Pause::new()));
        (token.clone(), pause.clone(), Filter::new(token, pause))
    }

    const CTRL_SHIFT: Held = Held {
        ctrl: true,
        shift: true,
        other: false,
    };

    #[test]
    fn using_the_computer_while_asked_does_not_stop() {
        let (token, pause, mut f) = asked();
        let run = token.begin_run().expect("idle");
        let question = pause.begin();
        for x in 0..50 {
            f.mouse_moved((x * 20, 0), x as u32, Instant::now());
        }
        f.mouse_used();
        for vk in [VK_C, 0x41, VK_LCONTROL] {
            assert_eq!(f.key(vk, true, NONE, true), Pass);
            assert_eq!(f.key(vk, false, NONE, true), Pass);
        }
        assert!(run.is_live());
        assert!(!question.take_yes() && !question.take_no());

        // The hand comes to rest, but a click is a stop again.
        drop(question);
        for x in 0..50 {
            f.mouse_moved((x * 20, 0), 100 + x as u32, Instant::now());
        }
        assert!(run.is_live());
        f.mouse_used();
        assert!(!run.is_live());
    }

    #[test]
    fn the_mouse_stops_the_agent_again_soon_after_the_answer() {
        let (token, pause, mut f) = asked();
        let run = token.begin_run().expect("idle");
        drop(pause.begin());
        let later = Instant::now() + std::time::Duration::from_secs(2);
        f.mouse_moved((0, 0), 0, later);
        f.mouse_moved((90, 0), 1, later);
        assert!(!run.is_live());
    }

    #[test]
    fn ctrl_c_stops_while_asked() {
        let (token, pause, mut f) = asked();
        let run = token.begin_run().expect("idle");
        let _question = pause.begin();
        press_ctrl(&mut f);
        assert!(run.is_live(), "Ctrl may be the start of the answer");
        assert_eq!(f.key(VK_C, true, CTRL, true), Swallow);
        assert!(!run.is_live());
        assert_eq!(f.key(VK_C, true, CTRL, true), Swallow, "it repeats");
        assert_eq!(f.key(VK_C, false, CTRL, true), Swallow);
    }

    #[test]
    fn only_a_person_can_press_yes() {
        let (token, pause, mut f) = asked();
        let run = token.begin_run().expect("idle");
        let question = pause.begin();
        let with_alt = Held {
            other: true,
            ..CTRL_SHIFT
        };
        for (held, is_real) in [
            (CTRL_SHIFT, false),
            (CTRL, true),
            (NONE, true),
            (with_alt, true),
        ] {
            assert_eq!(f.key(VK_Y, true, held, is_real), Pass);
            assert_eq!(f.key(VK_Y, false, held, is_real), Pass);
            assert!(!question.take_yes());
        }
        assert_eq!(f.key(VK_Y, true, CTRL_SHIFT, true), Swallow);
        assert!(question.take_yes() && !question.take_yes());
        drop(question);
        assert_eq!(f.key(VK_Y, true, CTRL_SHIFT, true), Swallow, "it repeats");
        assert_eq!(f.key(VK_Y, false, NONE, true), Swallow);
        assert!(run.is_live());
        // Without a question it is a key like any other.
        assert_eq!(f.key(VK_Y, true, CTRL_SHIFT, true), Pass);
        assert!(!run.is_live());
    }

    #[test]
    fn escape_means_no_and_an_old_answer_is_forgotten() {
        let (token, pause, mut f) = asked();
        let _run = token.begin_run().expect("idle");
        let question = pause.begin();
        assert_eq!(f.key(VK_ESCAPE, true, NONE, true), Swallow);
        assert_eq!(f.key(VK_ESCAPE, false, NONE, true), Swallow);
        drop(question);
        let next = pause.begin();
        assert!(!next.take_no());
    }
}
