//! Lends the user's clipboard for one paste and gives it back.
//!
//! An app that is slow for a moment mixes up fast typing, but a pasted text
//! arrives in one piece. What the user had copied is never looked at, written
//! to a disk or logged.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{Error, PCWSTR, Result as WinResult, w};

const CF_UNICODETEXT: u32 = 13;

/// Shows that the text on the clipboard is still ours.
const OURS: PCWSTR = w!("skymitt");
/// Keeps the text out of the clipboard history and away from other computers.
/// <https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats>
const NOT_FOR_HISTORY: [PCWSTR; 3] = [
    w!("ExcludeClipboardContentFromMonitorProcessing"),
    w!("CanIncludeInClipboardHistory"),
    w!("CanUploadToCloudClipboard"),
];

/// The program that owns the clipboard may have to make its content first.
const LIMIT: Duration = Duration::from_secs(1);
/// A slow app may read the clipboard this much later. Giving it back too early
/// would paste what the user had copied.
const SLOWEST_PASTE: Duration = Duration::from_millis(2500);
/// More than this is not kept. A picture of a 4K screen needs about 33 MB.
const MOST: usize = 256 << 20;

/// What was on the clipboard. Gives it back when dropped.
pub(crate) struct Borrowed {
    before: Vec<(u32, Vec<u8>)>,
    pasted: Option<Instant>,
    has_arrived: bool,
}

/// Holds what the user copied, so it shows nothing.
impl fmt::Debug for Borrowed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Borrowed")
    }
}

impl Borrowed {
    /// Puts the text on the clipboard. `None` if that did not work in time.
    /// Then the clipboard is as before.
    pub(crate) fn lend_for(text: &str) -> Option<Self> {
        let lines = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let text: Vec<u8> = lines
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        // Reading asks the program that owns the clipboard, which may hang.
        let is_wanted = Arc::new(AtomicBool::new(true));
        let (done, answer) = mpsc::channel();
        let still_wanted = is_wanted.clone();
        thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let lent = Open::new().and_then(|clipboard| {
                    let before = clipboard.save();
                    if !still_wanted.swap(false, Ordering::SeqCst) {
                        return None;
                    }
                    let borrowed = Self {
                        before,
                        pasted: None,
                        has_arrived: false,
                    };
                    let mut content = vec![(CF_UNICODETEXT, text), (named(OURS), vec![1])];
                    keep_out_of_history(&mut content);
                    if clipboard.replace(&content).is_err() {
                        let _ = clipboard.replace(&borrowed.before);
                        return None;
                    }
                    Some(borrowed)
                });
                let _ = done.send(lent);
            })
            .ok()?;
        match answer.recv_timeout(LIMIT) {
            Ok(lent) => lent,
            // It has begun to write, and that is quick.
            Err(_) if !is_wanted.swap(false, Ordering::SeqCst) => answer.recv().ok().flatten(),
            Err(_) => None,
        }
    }

    pub(crate) fn pasted(&mut self) {
        self.pasted = Some(Instant::now());
    }

    /// The text is in the app, so nobody has to wait any more.
    pub(crate) fn arrived(&mut self) {
        self.has_arrived = true;
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        if let Some(pasted) = self.pasted.filter(|_| !self.has_arrived) {
            thread::sleep(SLOWEST_PASTE.saturating_sub(pasted.elapsed()));
        }
        if let Some(clipboard) = Open::new() {
            // Someone may have copied something new in the meantime.
            // SAFETY: takes a plain value.
            if unsafe { IsClipboardFormatAvailable(named(OURS)) }.is_ok() {
                // It is in the history already, if the user wants one.
                if !self.before.is_empty() {
                    keep_out_of_history(&mut self.before);
                }
                let _ = clipboard.replace(&self.before);
            }
        }
    }
}

fn keep_out_of_history(content: &mut Vec<(u32, Vec<u8>)>) {
    for name in NOT_FOR_HISTORY.map(named) {
        if content.iter().all(|(format, _)| *format != name) {
            content.push((name, vec![0; 4]));
        }
    }
}

/// The clipboard, closed again when dropped.
struct Open {
    owner: HWND,
}

impl Open {
    fn new() -> Option<Self> {
        const TRIES: u32 = 15;
        (0..TRIES).find_map(|i| {
            if i > 0 {
                thread::sleep(Duration::from_millis(20));
            }
            // The owner must be a window, or Windows does not take new content.
            // It lives only as long as the clipboard is open, so nobody waits
            // for an answer from it.
            // SAFETY: the class is one of Windows, and all other values are plain.
            unsafe {
                let owner = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    None,
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
                .ok()?;
                let opened = OpenClipboard(Some(owner));
                if opened.is_err() {
                    let _ = DestroyWindow(owner);
                }
                opened.ok().map(|()| Self { owner })
            }
        })
    }

    fn save(&self) -> Vec<(u32, Vec<u8>)> {
        let mut before = Vec::new();
        let (mut format, mut size) = (0, 0);
        loop {
            // SAFETY: the clipboard is open.
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                return before;
            }
            if !is_plain_memory(format) {
                continue;
            }
            // SAFETY: the clipboard is open, and this format is plain memory.
            let bytes = unsafe { GetClipboardData(format) }
                .ok()
                .and_then(|data| read(HGLOBAL(data.0)));
            if let Some(bytes) = bytes.filter(|bytes| size + bytes.len() <= MOST) {
                size += bytes.len();
                before.push((format, bytes));
            }
        }
    }

    fn replace(&self, content: &[(u32, Vec<u8>)]) -> WinResult<()> {
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() }?;
        for (format, bytes) in content {
            let memory = write(bytes)?;
            // SAFETY: the clipboard is open, and it takes over the memory if
            // this works. If not, the memory is still ours.
            unsafe {
                if let Err(error) = SetClipboardData(*format, Some(HANDLE(memory.0))) {
                    let _ = GlobalFree(Some(memory));
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: we opened it and made the window on this thread.
        unsafe {
            let _ = CloseClipboard();
            let _ = DestroyWindow(self.owner);
        }
    }
}

/// Other formats are handles of drawing objects, or belong to one program.
/// Windows makes a bitmap again from the plain picture beside it.
fn is_plain_memory(format: u32) -> bool {
    const BITMAP: u32 = 2;
    const METAFILE: u32 = 3;
    const PALETTE: u32 = 9;
    const ENHANCED_METAFILE: u32 = 14;
    match format {
        BITMAP | METAFILE | PALETTE | ENHANCED_METAFILE => false,
        // For the display of one program, private formats, drawing objects.
        0x80..=0x8F | 0x200..=0x3FF => false,
        // These point into the program that copied.
        0xC000.. => !matches!(
            name_of(format).as_str(),
            "DataObject" | "Ole Private Data" | "skymitt"
        ),
        _ => true,
    }
}

fn named(name: PCWSTR) -> u32 {
    // SAFETY: all names are static.
    unsafe { RegisterClipboardFormatW(name) }
}

fn name_of(format: u32) -> String {
    let mut name = [0; 64];
    // SAFETY: the buffer is valid for writing.
    let length = unsafe { GetClipboardFormatNameW(format, &mut name) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)])
}

fn read(memory: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: Windows gave us this memory, and it stays valid while the
    // clipboard is open. We read not more than its size.
    unsafe {
        let start = GlobalLock(memory);
        if start.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(start.cast::<u8>(), GlobalSize(memory)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

fn write(bytes: &[u8]) -> WinResult<HGLOBAL> {
    // SAFETY: the new memory has at least the size that we copy.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let start = GlobalLock(memory);
        if start.is_null() {
            let error = Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), start.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Vec<(u32, Vec<u8>)> {
        Open::new().expect("the clipboard").save()
    }

    #[test]
    fn handles_of_other_programs_are_not_read_as_memory() {
        for format in [
            2,
            3,
            9,
            14,
            0x80,
            0x82,
            0x200,
            0x3FF,
            named(w!("DataObject")),
        ] {
            assert!(!is_plain_memory(format), "{format}");
        }
        // Text, a picture, files and web content.
        for format in [1, 8, CF_UNICODETEXT, 15, 17, named(w!("HTML Format"))] {
            assert!(is_plain_memory(format), "{format}");
        }
    }

    #[test]
    #[ignore = "uses the clipboard"]
    fn the_clipboard_comes_back_with_text_pictures_and_files() {
        let users = content();
        let picture = named(w!("skymitt test"));
        let mine = vec![
            (CF_UNICODETEXT, vec![65, 0, 0, 0]),
            (picture, vec![7; 4_000_000]),
        ];
        let put = |content: &[_]| {
            let clipboard = Open::new().expect("the clipboard");
            clipboard.replace(content).expect("new content");
        };
        put(&mine);

        let borrowed = Borrowed::lend_for("é\n😀").expect("the clipboard");
        let text = content().into_iter().find(|(f, _)| *f == CF_UNICODETEXT);
        let expected: Vec<u8> = "é\r\n😀\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(text.expect("text").1.starts_with(&expected));
        drop(borrowed);
        let after = content();
        for (format, bytes) in &mine {
            let same = |(f, b): &&(u32, Vec<u8>)| f == format && b.starts_with(bytes);
            assert!(after.iter().any(|entry| same(&entry)), "{format}");
        }

        // What somebody copies in the meantime stays.
        let borrowed = Borrowed::lend_for("ours").expect("the clipboard");
        put(&[(CF_UNICODETEXT, vec![66, 0, 0, 0])]);
        drop(borrowed);
        let text = content().into_iter().find(|(f, _)| *f == CF_UNICODETEXT);
        assert!(text.expect("text").1.starts_with(&[66, 0, 0, 0]));
        put(&users);
    }
}
