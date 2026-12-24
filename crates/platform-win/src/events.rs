//! Turns text, keys and clicks into input events. Every batch made here also
//! releases what it presses.

use skymitt_core::{Button, Click, Direction, Key, KeyCombo, Modifiers, ScreenPoint};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// The focus is checked again after this many characters.
const CHARS_PER_CHECK: usize = 8;

/// One notch of the mouse wheel. Windows calls it `WHEEL_DELTA`.
const NOTCH: i32 = 120;

/// Events that are sent together. Keep it short: while a keyboard hook is
/// active, Windows takes a few milliseconds for each event, and nothing can
/// stop a batch that was sent.
pub(crate) type Batch = Vec<Event>;

/// One event, without our tag. Has no `Debug`, because it can hold typed text.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Event {
    Key {
        vk: VIRTUAL_KEY,
        scan: u16,
        flags: KEYBD_EVENT_FLAGS,
    },
    Mouse {
        dx: i32,
        dy: i32,
        /// How far the wheel turns. Zero for other events.
        wheel: i32,
        flags: MOUSE_EVENT_FLAGS,
    },
}

impl Event {
    pub(crate) fn is_release(&self) -> bool {
        match self {
            Self::Key { flags, .. } => flags.contains(KEYEVENTF_KEYUP),
            Self::Mouse { flags, .. } => [
                MOUSEEVENTF_LEFTUP,
                MOUSEEVENTF_RIGHTUP,
                MOUSEEVENTF_MIDDLEUP,
            ]
            .iter()
            .any(|up| flags.contains(*up)),
        }
    }
}

/// Makes one batch for each character, in groups between two focus checks.
/// Sends characters as Unicode, so the keyboard layout does not matter.
pub(crate) fn text(text: &str) -> Vec<Vec<Batch>> {
    let chars: Vec<char> = text.replace("\r\n", "\n").chars().collect();
    chars
        .chunks(CHARS_PER_CHECK)
        .map(|chunk| chunk.iter().map(|c| character(*c)).collect())
        .collect()
}

fn character(c: char) -> Batch {
    if matches!(c, '\n' | '\r') {
        return vec![key(VK_RETURN, true), key(VK_RETURN, false)];
    }
    let unit = |scan: u16, up| Event::Key {
        vk: VIRTUAL_KEY(0),
        scan,
        flags: KEYEVENTF_UNICODE | up,
    };
    c.encode_utf16(&mut [0; 2])
        .iter()
        .flat_map(|u| [unit(*u, KEYBD_EVENT_FLAGS(0)), unit(*u, KEYEVENTF_KEYUP)])
        .collect()
}

/// `None` if this key cannot be pressed.
pub(crate) fn combo(combo: KeyCombo) -> Option<Batch> {
    let m = combo.modifiers;
    if let Key::Char(c) = combo.key
        && !(m.ctrl || m.alt || m.win || m.shift)
    {
        return (!c.is_control()).then(|| character(c));
    }
    let vk = virtual_key(combo.key)?;
    let held = modifier_keys(m);
    let presses = held.iter().copied().chain([vk]).map(|vk| key(vk, true));
    let releases = [vk]
        .into_iter()
        .chain(held.iter().rev().copied())
        .map(|vk| key(vk, false));
    Some(presses.chain(releases).collect())
}

fn modifier_keys(m: Modifiers) -> Vec<VIRTUAL_KEY> {
    [
        (m.ctrl, VK_LCONTROL),
        (m.alt, VK_LMENU),
        (m.shift, VK_LSHIFT),
        (m.win, VK_LWIN),
    ]
    .iter()
    .filter(|(is_on, _)| *is_on)
    .map(|(_, vk)| *vk)
    .collect()
}

/// The keys to press, in this order, for holding them together. `None` if one
/// of them cannot be pressed.
pub(crate) fn held_keys(modifiers: Modifiers, keys: &[Key]) -> Option<Vec<VIRTUAL_KEY>> {
    let keys: Option<Vec<_>> = keys.iter().map(|key| virtual_key(*key)).collect();
    Some([modifier_keys(modifiers), keys?].concat())
}

fn virtual_key(key: Key) -> Option<VIRTUAL_KEY> {
    Some(match key {
        // These have the same code under every layout.
        Key::Char(c) if c.is_ascii_alphanumeric() => VIRTUAL_KEY(c.to_ascii_uppercase() as u16),
        Key::Char(' ') | Key::Space => VK_SPACE,
        // Where other characters are depends on the layout. Better not to
        // press anything than the wrong shortcut.
        Key::Char(_) => return None,
        Key::Enter => VK_RETURN,
        Key::Tab => VK_TAB,
        Key::Escape => VK_ESCAPE,
        Key::Backspace => VK_BACK,
        Key::Delete => VK_DELETE,
        Key::Home => VK_HOME,
        Key::End => VK_END,
        Key::PageUp => VK_PRIOR,
        Key::PageDown => VK_NEXT,
        Key::Up => VK_UP,
        Key::Down => VK_DOWN,
        Key::Left => VK_LEFT,
        Key::Right => VK_RIGHT,
        Key::Function(n @ 1..=24) => VIRTUAL_KEY(VK_F1.0 + u16::from(n) - 1),
        Key::Function(_) => return None,
        Key::PlayPause => VK_MEDIA_PLAY_PAUSE,
        Key::NextTrack => VK_MEDIA_NEXT_TRACK,
        Key::PreviousTrack => VK_MEDIA_PREV_TRACK,
        Key::StopMedia => VK_MEDIA_STOP,
        Key::VolumeUp => VK_VOLUME_UP,
        Key::VolumeDown => VK_VOLUME_DOWN,
        Key::Mute => VK_VOLUME_MUTE,
    })
}

pub(crate) fn key(vk: VIRTUAL_KEY, down: bool) -> Event {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    // Without this flag, Windows takes these for keys of the number pad, and
    // Shift with them does something else.
    if matches!(
        vk,
        VK_DELETE
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_UP
            | VK_DOWN
            | VK_LEFT
            | VK_RIGHT
            | VK_LWIN
            | VK_MEDIA_PLAY_PAUSE
            | VK_MEDIA_NEXT_TRACK
            | VK_MEDIA_PREV_TRACK
            | VK_MEDIA_STOP
            | VK_VOLUME_UP
            | VK_VOLUME_DOWN
            | VK_VOLUME_MUTE
    ) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    // SAFETY: takes plain values. Some apps look only at the scan code.
    let scan = unsafe { MapVirtualKeyW(vk.0.into(), MAPVK_VK_TO_VSC) } as u16;
    Event::Key { vk, scan, flags }
}

/// All screens together, in physical pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Desktop {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// The user swapped the mouse buttons.
    pub is_swapped: bool,
}

/// Moves the mouse and clicks. `None` if the point is not on the desktop.
pub(crate) fn click(click: Click, x: i32, y: i32, desktop: &Desktop) -> Option<Batch> {
    let place = place(x, y, desktop)?;
    let button = if click == Click::Right {
        Button::Right
    } else {
        Button::Left
    };
    let (down, up) = button_flags(button, desktop);
    let press = [down, up].map(mouse);
    let times = if click == Click::Double { 2 } else { 1 };
    let mut events = vec![place];
    events.extend(press.repeat(times));
    Some(events)
}

/// The events that press and release this button.
pub(crate) fn button_flags(
    button: Button,
    desktop: &Desktop,
) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match (button, desktop.is_swapped) {
        (Button::Middle, _) => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        (Button::Left, false) | (Button::Right, true) => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        (Button::Right, false) | (Button::Left, true) => {
            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
        }
    }
}

pub(crate) fn mouse(flags: MOUSE_EVENT_FLAGS) -> Event {
    Event::Mouse {
        dx: 0,
        dy: 0,
        wheel: 0,
        flags,
    }
}

/// Moves the mouse from where it is. A game that has taken the pointer turns
/// the view by it.
pub(crate) fn turn(dx: i32, dy: i32) -> Event {
    Event::Mouse {
        dx,
        dy,
        wheel: 0,
        flags: MOUSEEVENTF_MOVE,
    }
}

pub(crate) fn place(x: i32, y: i32, desktop: &Desktop) -> Option<Event> {
    Some(Event::Mouse {
        dx: absolute(x, desktop.left, desktop.width)?,
        dy: absolute(y, desktop.top, desktop.height)?,
        wheel: 0,
        flags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    })
}

/// Moves the mouse and does nothing else. `None` if the point is not on the
/// desktop.
pub(crate) fn hover(x: i32, y: i32, desktop: &Desktop) -> Option<Batch> {
    // Some programs open a menu only when they see the mouse move over it.
    let near = place(x + 1, y, desktop).or_else(|| place(x - 1, y, desktop))?;
    Some(vec![near, place(x, y, desktop)?])
}

/// The parts of a drag, and the event that lets go. Programs begin a drag only
/// when the mouse moves some pixels while the button is down.
pub(crate) fn drag(
    path: &[ScreenPoint],
    button: Button,
    desktop: &Desktop,
) -> Option<(Vec<Batch>, MOUSE_EVENT_FLAGS)> {
    const MOVES: i32 = 10;
    /// Drawing programs join the places that they see, so long steps are fine.
    const FAR: i32 = 40;
    let start = path.first()?;
    let is_direct = path.len() == 2;
    let (down, up) = button_flags(button, desktop);
    let mut parts = vec![vec![place(start.x, start.y, desktop)?, mouse(down)]];
    for (from, to) in path.iter().zip(&path[1..]) {
        let far = (to.x - from.x).abs().max((to.y - from.y).abs());
        let moves = if is_direct {
            MOVES
        } else {
            (far / FAR).clamp(1, MOVES)
        };
        for i in 1..=moves {
            let between = |a: i32, b: i32| a + (b - a) * i / moves;
            let (x, y) = (between(from.x, to.x), between(from.y, to.y));
            parts.push(vec![place(x, y, desktop)?]);
        }
    }
    parts.push(vec![mouse(up)]);
    Some((parts, up))
}

/// Moves the mouse, then turns the wheel one notch per batch, so that a stop
/// is seen between notches. `None` if the point is not on the desktop.
pub(crate) fn scroll(
    direction: Direction,
    steps: u8,
    x: i32,
    y: i32,
    desktop: &Desktop,
) -> Option<Vec<Batch>> {
    // One notch. Up and right are positive.
    let (flags, wheel) = match direction {
        Direction::Up => (MOUSEEVENTF_WHEEL, NOTCH),
        Direction::Down => (MOUSEEVENTF_WHEEL, -(NOTCH)),
        Direction::Right => (MOUSEEVENTF_HWHEEL, NOTCH),
        Direction::Left => (MOUSEEVENTF_HWHEEL, -(NOTCH)),
    };
    let notch = Event::Mouse {
        dx: 0,
        dy: 0,
        wheel,
        flags,
    };
    let mut batches: Vec<Batch> = (0..steps).map(|_| vec![notch]).collect();
    batches.first_mut()?.insert(0, place(x, y, desktop)?);
    Some(batches)
}

/// Windows divides the desktop into 65536 steps and rounds down, so we round
/// up to land on the exact pixel.
fn absolute(at: i32, start: i32, size: i32) -> Option<i32> {
    let offset = i64::from(at) - i64::from(start);
    let size = i64::from(size);
    (0..size)
        .contains(&offset)
        .then(|| ((offset * 65_536 + size - 1) / size) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use skymitt_core::Modifiers;

    /// Plays the events and returns what was typed, with `\n` for Enter.
    fn typed(batches: &[Batch]) -> String {
        let mut units = Vec::new();
        for event in batches.iter().flatten().filter(|e| !e.is_release()) {
            match event {
                Event::Key { vk, .. } if *vk == VK_RETURN => units.push(b'\n'.into()),
                Event::Key { vk, scan, .. } if vk.0 == 0 => units.push(*scan),
                _ => panic!("unexpected event"),
            }
        }
        String::from_utf16(&units).expect("no broken characters")
    }

    fn pressed_keys(events: &[Event]) -> Vec<(u16, bool)> {
        events
            .iter()
            .map(|e| match e {
                Event::Key { vk, .. } => (vk.0, !e.is_release()),
                Event::Mouse { .. } => panic!("a mouse event"),
            })
            .collect()
    }

    #[test]
    fn text_survives_and_no_character_is_split() {
        let sample = "Élève, où ça ? 😀👍🏽 ".repeat(9);
        let batches = text(&sample).concat();
        assert_eq!(typed(&batches), sample);
        for batch in &batches {
            typed(std::slice::from_ref(batch));
            assert!(batch.len() <= 4, "a stop must not wait for long");
            let releases = batch.iter().filter(|e| e.is_release()).count();
            assert_eq!(releases * 2, batch.len(), "nothing stays held");
        }
        assert_eq!(typed(&text("a\r\nb\nc").concat()), "a\nb\nc");
        assert!(text("").is_empty());
    }

    #[test]
    fn combos_release_in_reverse_order() {
        let modifiers = Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        let press = |key| combo(KeyCombo { modifiers, key });
        let (ctrl, shift, a) = (VK_LCONTROL.0, VK_LSHIFT.0, VK_A.0);
        assert_eq!(
            pressed_keys(&press(Key::Char('a')).expect("a key")),
            [
                (ctrl, true),
                (shift, true),
                (a, true),
                (a, false),
                (shift, false),
                (ctrl, false)
            ]
        );
        assert!(press(Key::Char('é')).is_none());
        assert!(press(Key::Function(25)).is_none());
        let play = combo(KeyCombo {
            modifiers: Modifiers::default(),
            key: Key::PlayPause,
        })
        .expect("a key");
        assert_eq!(
            pressed_keys(&play),
            [
                (VK_MEDIA_PLAY_PAUSE.0, true),
                (VK_MEDIA_PLAY_PAUSE.0, false)
            ]
        );
        let f12 = press(Key::Function(12)).expect("a key");
        assert_eq!(pressed_keys(&f12)[2].0, VK_F12.0);
    }

    #[test]
    fn clicks_land_on_the_exact_pixel_of_every_screen() {
        for (left, width) in [(0, 1366), (-1920, 1920 + 2560), (-3840, 3840 + 1366)] {
            for x in left..left + width {
                let n = i64::from(absolute(x, left, width).expect("inside"));
                assert_eq!(n * i64::from(width) / 65_536 + i64::from(left), x.into());
            }
            assert_eq!(absolute(left - 1, left, width), None);
            assert_eq!(absolute(left + width, left, width), None);
        }
    }

    #[test]
    fn a_swapped_mouse_still_clicks_the_main_button() {
        let count = |kind, is_swapped, flag| {
            let desktop = Desktop {
                left: 0,
                top: 0,
                width: 100,
                height: 100,
                is_swapped,
            };
            let events = click(kind, 5, 5, &desktop).expect("inside");
            let is_flag = |e: &&Event| matches!(e, Event::Mouse { flags, .. } if *flags == flag);
            events.iter().filter(is_flag).count()
        };
        assert_eq!(count(Click::Single, false, MOUSEEVENTF_LEFTDOWN), 1);
        assert_eq!(count(Click::Double, false, MOUSEEVENTF_LEFTUP), 2);
        assert_eq!(count(Click::Right, false, MOUSEEVENTF_RIGHTDOWN), 1);
        assert_eq!(count(Click::Single, true, MOUSEEVENTF_RIGHTDOWN), 1);
        assert_eq!(count(Click::Right, true, MOUSEEVENTF_LEFTDOWN), 1);
    }

    #[test]
    fn a_drag_holds_the_button_from_start_to_end() {
        let desktop = Desktop {
            left: 0,
            top: 0,
            width: 1000,
            height: 1000,
            is_swapped: false,
        };
        let at = |x, y| ScreenPoint { x, y };
        let (parts, release) =
            drag(&[at(10, 10), at(900, 500)], Button::Left, &desktop).expect("on it");
        let events = parts.concat();
        let is = |e: &Event, wanted: MOUSE_EVENT_FLAGS| matches!(e, Event::Mouse { flags, .. } if *flags == wanted);
        assert!(is(&events[1], MOUSEEVENTF_LEFTDOWN));
        assert!(is(&events[events.len() - 1], release));
        assert_eq!(events.iter().filter(|e| e.is_release()).count(), 1);
        let last_place = &events[events.len() - 2];
        assert!(*last_place == place(900, 500, &desktop).expect("a place"));
        assert!(drag(&[at(10, 10), at(1000, 500)], Button::Left, &desktop).is_none());

        let corners = [at(10, 10), at(90, 10), at(90, 90)];
        let (parts, _) = drag(&corners, Button::Left, &desktop).expect("on it");
        for corner in corners {
            let corner = place(corner.x, corner.y, &desktop).expect("a place");
            assert!(parts.concat().contains(&corner), "every corner is reached");
        }
    }

    #[test]
    fn scrolling_moves_once_then_turns_one_notch_per_batch() {
        let desktop = Desktop {
            left: -100,
            top: 0,
            width: 1000,
            height: 500,
            is_swapped: false,
        };
        let batches = scroll(Direction::Down, 3, 0, 10, &desktop).expect("on the desktop");
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].len(), 2, "the mouse moves first");
        for batch in &batches {
            let Some(Event::Mouse { wheel, flags, .. }) = batch.last() else {
                panic!("a mouse event");
            };
            assert_eq!((*wheel, *flags), (-(NOTCH), MOUSEEVENTF_WHEEL));
            assert!(batch.iter().all(|e| !e.is_release()), "nothing is held");
        }
        let Some(Event::Mouse { wheel, flags, .. }) =
            scroll(Direction::Left, 1, 0, 10, &desktop).and_then(|b| b[0].last().copied())
        else {
            panic!("a mouse event");
        };
        assert_eq!((wheel, flags), (-(NOTCH), MOUSEEVENTF_HWHEEL));
        assert!(scroll(Direction::Up, 0, 0, 10, &desktop).is_none());
        assert!(scroll(Direction::Up, 1, 900, 10, &desktop).is_none());
    }
}
