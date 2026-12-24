//! Hides the user's own mouse pointer while the agent's pointer is there, so
//! that there is only one.
//!
//! Windows shows it again by itself if this program ends in any way, also if it
//! is killed (measured).

use windows::Win32::UI::Magnification::{MagInitialize, MagShowSystemCursor, MagUninitialize};

/// Belongs to one thread. The pointer comes back when this is dropped.
#[derive(Debug, Default)]
pub(crate) struct HiddenMouse {
    is_hidden: bool,
    /// Windows refused once, so it is left alone.
    is_refused: bool,
}

impl HiddenMouse {
    pub(crate) fn set(&mut self, is_hidden: bool) {
        if self.is_hidden == is_hidden || self.is_refused {
            return;
        }
        if is_hidden {
            // SAFETY: both take plain values and concern only this program.
            self.is_hidden =
                unsafe { MagInitialize().as_bool() && MagShowSystemCursor(false).as_bool() };
            self.is_refused = !self.is_hidden;
        } else {
            self.show();
        }
    }

    fn show(&mut self) {
        // SAFETY: as above.
        unsafe {
            let _ = MagShowSystemCursor(true);
            let _ = MagUninitialize();
        }
        self.is_hidden = false;
    }
}

impl Drop for HiddenMouse {
    fn drop(&mut self) {
        if self.is_hidden {
            self.show();
        }
    }
}
