//! What our own window needs from Windows. The agent never uses any of this.

use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW, SW_SHOWNORMAL,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Closes the terminal that Windows opened only for this program. One that the
/// user works in stays. Newer versions of Windows do not open it (`build.rs` of
/// the app).
pub fn leave_own_console() {
    let mut programs = [0; 2];
    // SAFETY: the list has room for two, and both calls only concern this program.
    unsafe {
        if GetConsoleProcessList(&mut programs) == 1 {
            let _ = FreeConsole();
        }
    }
}

/// Shows a page in the browser of the user. The address is a part of the program,
/// never something that was read or typed.
pub fn open_page(address: &'static str) {
    if !address.starts_with("https://") {
        return;
    }
    // SAFETY: the texts outlive the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(address),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Shows an error to somebody who did not start this in a terminal.
pub fn show_error(words: &str) {
    // SAFETY: the texts outlive the call, which returns when the box is closed.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(words),
            w!("Skymitt"),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Lets the window of a program that we have started come to the front. Works
/// only right after a click on something of ours.
pub fn let_in_front(program: u32) {
    // SAFETY: a plain call. If it fails, the window opens behind the others.
    let _ = unsafe { AllowSetForegroundWindow(program) };
}
