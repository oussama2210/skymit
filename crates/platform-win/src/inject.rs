//! Sends keyboard and mouse events that carry our private tag, and remembers what we hold
//! down. Stays private to this crate: outside it, input only goes through the
//! gate and `InputSink`.

use std::sync::{Mutex, MutexGuard, PoisonError};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MOUSE_EVENT_FLAGS, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};

use crate::events::{self, Event};

/// Marks our own events in `dwExtraInfo`. Anything without it is the user.
pub(crate) const TAG: usize = 0x5350_4456;

/// A key code with no meaning in Windows, used to test that the hook is alive.
const VK_UNASSIGNED: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// How much of a batch Windows accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sent {
    All,
    Nothing,
    Part,
}

#[derive(Debug, Default)]
pub(crate) struct Injector {
    held: Mutex<Vec<VIRTUAL_KEY>>,
    /// Releases the mouse button that a drag holds.
    held_button: Mutex<Option<MOUSE_EVENT_FLAGS>>,
    /// When the last batch was finished.
    #[cfg(test)]
    pub(crate) last_batch: Mutex<Option<std::time::Instant>>,
}

impl Injector {
    /// Sends a whole batch at once, so no input by the user gets in between.
    /// Leaves nothing held down, even if Windows accepts only a part.
    pub(crate) fn batch(&self, events: &[Event]) -> Sent {
        let inputs: Vec<INPUT> = events.iter().map(input).collect();
        // SAFETY: every INPUT is fully initialised with the union field that
        // matches its type, and the size is that of INPUT.
        let accepted = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } as usize;
        #[cfg(test)]
        {
            *self.last_batch.lock().expect("no panic") = Some(std::time::Instant::now());
        }
        if accepted == events.len() {
            return Sent::All;
        }
        if accepted == 0 {
            return Sent::Nothing;
        }
        for event in events[accepted..].iter().filter(|e| e.is_release()) {
            send(input(event));
        }
        Sent::Part
    }

    /// Sends the first or the last part of a drag. `release` lets go of the
    /// button again.
    pub(crate) fn drag(&self, events: &[Event], release: MOUSE_EVENT_FLAGS) -> Sent {
        // Keep the lock while sending, so a stop cannot miss the button.
        let mut held = self.held_button();
        *held = Some(release);
        let sent = self.batch(events);
        let is_last =
            matches!(events.last(), Some(Event::Mouse { flags, .. }) if *flags == release);
        if sent == Sent::All && is_last {
            *held = None;
        }
        sent
    }

    /// Presses a mouse button and leaves it down. `up` lets go of it again.
    pub(crate) fn press_button(&self, down: MOUSE_EVENT_FLAGS, up: MOUSE_EVENT_FLAGS) -> bool {
        // Keep the lock while sending, so a stop cannot miss the button.
        let mut held = self.held_button();
        *held = Some(up);
        send(input(&events::mouse(down)))
    }

    pub(crate) fn release_button(&self) {
        if let Some(up) = self.held_button().take() {
            send(input(&events::mouse(up)));
        }
    }

    /// Presses or releases one key, for holding it over a longer time.
    /// Returns `false` if Windows did not accept the event.
    pub(crate) fn key(&self, vk: VIRTUAL_KEY, down: bool) -> bool {
        // Keep the lock while sending, so a release cannot miss a key.
        let mut held = self.held();
        held.retain(|k| *k != vk);
        if down {
            held.push(vk);
        }
        // Games look at the scan code, which `send_key` leaves out.
        send(input(&events::key(vk, down)))
    }

    /// Sends a release that no app reacts to.
    pub(crate) fn ping(&self) -> bool {
        send_key(VK_UNASSIGNED, false, TAG)
    }

    /// Releases the mouse button and every key that we hold, the last one first.
    pub(crate) fn release_all(&self) {
        self.release_button();
        while let Some(vk) = self.held().pop() {
            send(input(&events::key(vk, false)));
        }
    }

    fn held_button(&self) -> MutexGuard<'_, Option<MOUSE_EVENT_FLAGS>> {
        self.held_button
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn held(&self) -> MutexGuard<'_, Vec<VIRTUAL_KEY>> {
        // Releasing keys matters more than a panic somewhere else.
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        self.release_all();
    }
}

pub(crate) fn send_key(vk: VIRTUAL_KEY, down: bool, tag: usize) -> bool {
    let flags = if down {
        KEYBD_EVENT_FLAGS::default()
    } else {
        KEYEVENTF_KEYUP
    };
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag,
            },
        },
    })
}

fn input(event: &Event) -> INPUT {
    match *event {
        Event::Key { vk, scan, flags } => INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: TAG,
                },
            },
        },
        Event::Mouse {
            dx,
            dy,
            wheel,
            flags,
        } => INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: wheel as _,
                    dwFlags: flags,
                    dwExtraInfo: TAG,
                    ..Default::default()
                },
            },
        },
    }
}

pub(crate) fn send(input: INPUT) -> bool {
    // SAFETY: the slice holds one fully initialised INPUT whose union field
    // matches its type, and the size is that of INPUT.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) == 1 }
}
