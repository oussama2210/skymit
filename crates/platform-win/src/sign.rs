//! Signs that several skymitt programs show each other. An AI program starts
//! its own server for each session, and `skymitt talk` runs beside them.
//!
//! A sign is a named object of Windows. It disappears with the program that
//! shows it, also after a crash. It carries no data.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SYNCHRONIZATION_ACCESS_RIGHTS};
use windows::core::{PCWSTR, w};

/// The right to wait for the object. Nothing else is needed to see it.
const SYNCHRONIZE: SYNCHRONIZATION_ACCESS_RIGHTS = SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// An AI uses the computer or listens.
    Task,
    /// The user's words are being typed for the AI.
    Typing,
    /// `skymitt talk` is running.
    Talk,
    /// Its cloud is on the screen.
    Ready,
    /// It should close.
    Leave,
    /// The window with the start button is open.
    Window,
}

impl Sign {
    fn name(self) -> PCWSTR {
        match self {
            Self::Task => w!("Local\\skymitt-task"),
            Self::Typing => w!("Local\\skymitt-typing"),
            Self::Talk => w!("Local\\skymitt-talk"),
            Self::Ready => w!("Local\\skymitt-ready"),
            Self::Leave => w!("Local\\skymitt-leave"),
            Self::Window => w!("Local\\skymitt-window"),
        }
    }

    /// Shows it until the returned value is dropped.
    pub fn show(self) -> Option<Shown> {
        // SAFETY: the name is static. We own the handle.
        unsafe { CreateEventW(None, true, false, self.name()) }
            .ok()
            .map(Shown)
    }

    /// Whether any program shows it, this one included.
    pub fn is_shown(self) -> bool {
        // SAFETY: the name is static, and we close the handle at once.
        unsafe {
            OpenEventW(SYNCHRONIZE, false, self.name())
                .map(|handle| CloseHandle(handle))
                .is_ok()
        }
    }
}

#[derive(Debug)]
pub struct Shown(HANDLE);

// SAFETY: an event handle may be used from every thread.
unsafe impl Send for Shown {}

impl Drop for Shown {
    fn drop(&mut self) {
        // SAFETY: we opened the handle and close it once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_goes_away_with_the_last_one_who_shows_it() {
        // The other signs could be shown by a real program right now.
        let first = Sign::Typing.show();
        let second = Sign::Typing.show();
        drop(first);
        assert!(Sign::Typing.is_shown());
        drop(second);
        assert!(!Sign::Typing.is_shown());
    }
}
