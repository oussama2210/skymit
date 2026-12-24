//! Finds the window to read, the app behind it, and its rights.

use skymitt_core::{AppId, Apps, Integrity, PrivateText, Scope, ScreenRect, WindowInfo};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, EnumChildWindows, EnumWindows, GA_ROOT, GA_ROOTOWNER, GWL_EXSTYLE,
    GWL_STYLE, GetAncestor, GetCursorInfo, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindowVisible,
    SW_RESTORE, SetForegroundWindow, ShowWindowAsync, WS_CAPTION, WS_EX_TOOLWINDOW, WS_POPUP,
    WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

use crate::ReadError;

/// A user reported that Premiere freezes for minutes when its window is read. It
/// is left alone until somebody has tried it.
const MAY_FREEZE: &str = "adobe premiere";
/// Windows apps from the Store live inside a window of this program.
const FRAME_HOST: &str = "applicationframehost.exe";

#[derive(Debug)]
pub(crate) struct Target {
    pub window: HWND,
    pub process: u32,
    pub info: WindowInfo,
    /// Menus and popups that belong to the window but are windows themselves.
    pub popups: Vec<HWND>,
    /// Only then can one of its elements have the keyboard focus.
    pub is_in_front: bool,
}

/// Reads nothing but the program name until the app is known to be allowed.
pub(crate) fn find(scope: &Scope, allowed: &Apps) -> Result<Target, ReadError> {
    let top_level = list_windows(None);
    // SAFETY: takes nothing and returns a handle, or null.
    let in_front = unsafe { GetForegroundWindow() };
    let window = match scope {
        Scope::Active => in_front,
        Scope::App(app) if !allowed.has(app) => return Err(ReadError::NotAllowed),
        Scope::App(app) => top_level
            .iter()
            .copied()
            .find(|w| {
                is_shown(*w)
                    && !is_tool(*w)
                    && (*w == in_front || !is_tooltip_or_menu(*w))
                    && app_of(*w).is_some_and(|(_, name)| name == *app)
            })
            .ok_or(ReadError::NoWindow)?,
    };
    if window.is_invalid() {
        return Err(ReadError::NoWindow);
    }
    let (process, app) = app_of(window).ok_or(ReadError::Failed)?;
    // SAFETY: takes nothing.
    if process == unsafe { GetCurrentProcessId() } || !allowed.has(&app) {
        return Err(ReadError::NotAllowed);
    }
    if app.as_str().starts_with(MAY_FREEZE) {
        return Err(ReadError::MayFreeze);
    }
    let integrity = integrity_of(process);
    if integrity != Integrity::Normal {
        return Err(ReadError::Elevated);
    }
    // SAFETY: takes a handle and allows any value.
    if unsafe { IsHungAppWindow(window) }.as_bool() {
        return Err(ReadError::NotResponding);
    }
    let popups: Vec<_> = top_level
        .into_iter()
        .filter(|w| is_popup_of(*w, window))
        .collect();
    let title = PrivateText::new(title_of(window));
    Ok(Target {
        window,
        process,
        is_in_front: in_front == window || popups.contains(&in_front),
        info: WindowInfo {
            app,
            title,
            integrity,
        },
        popups,
    })
}

/// Whether this is still the same window of the same app. Windows may give the
/// handle of a closed window to a new one.
pub(crate) fn is_unchanged(window: HWND, process: u32, info: &WindowInfo) -> bool {
    app_of(window).is_some_and(|(now, app)| now == process && app == info.app)
        && integrity_of(process) == Integrity::Normal
}

/// Whether keys go to this window or to one of its popups.
pub(crate) fn is_in_front(window: HWND) -> bool {
    // SAFETY: takes nothing and returns a handle, or null.
    let in_front = unsafe { GetForegroundWindow() };
    in_front == window || is_popup_of(in_front, window)
}

/// Whether a click here reaches this window or one of its popups.
pub(crate) fn is_at(window: HWND, point: POINT) -> bool {
    // SAFETY: take plain values and return a handle, or null.
    let top = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    top == window || is_popup_of(top, window)
}

/// Where the pointer is, if it is hidden, such as in a game that turns the view
/// with the mouse. `None` if it can be seen.
pub(crate) fn hidden_pointer() -> Option<POINT> {
    let mut pointer = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the pointer is valid for writing, and the size is right.
    unsafe { GetCursorInfo(&mut pointer) }.ok()?;
    (pointer.flags.0 & CURSOR_SHOWING.0 == 0).then_some(pointer.ptScreenPos)
}

fn is_shown(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    // SAFETY: the pointer and size describe `cloaked`, which outlives the call.
    unsafe {
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() && cloaked == 0
    }
}

/// The taskbar and the desktop belong to Explorer, but nobody means them.
fn is_tool(window: HWND) -> bool {
    // SAFETY: takes a handle and allows any value.
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    style & WS_EX_TOOLWINDOW.0 != 0
}

/// A tooltip lies above its app, but it is not what anybody means by the app.
/// It is still read, together with the window it belongs to.
fn is_tooltip_or_menu(window: HWND) -> bool {
    // SAFETY: takes a handle and allows any value.
    let owner = unsafe { GetAncestor(window, GA_ROOTOWNER) };
    // Some programs have a hidden owner for their main window.
    owner != window && !has_title_bar(window) && is_shown(owner)
}

fn has_title_bar(window: HWND) -> bool {
    // SAFETY: takes a handle and allows any value.
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    style & WS_CAPTION.0 == WS_CAPTION.0
}

fn is_popup_of(window: HWND, main: HWND) -> bool {
    if window == main || !is_shown(window) {
        return false;
    }
    // SAFETY: these calls take handles and allow any value.
    let (root_owner, style) = unsafe {
        (
            GetAncestor(window, GA_ROOTOWNER),
            GetWindowLongPtrW(window, GWL_STYLE) as u32,
        )
    };
    let is_menu = style & WS_POPUP.0 != 0 && !has_title_bar(window);
    root_owner == main || (is_menu && thread_and_process(window) == thread_and_process(main))
}

fn list_windows(parent: Option<HWND>) -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the pointer passed below, and Windows calls this
        // only while that call is running.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
        TRUE
    }
    let mut windows = Vec::new();
    let list = LPARAM((&raw mut windows) as isize);
    // SAFETY: `add` matches the signature, and `windows` outlives the call.
    unsafe {
        match parent {
            None => {
                let _ = EnumWindows(Some(add), list);
            }
            Some(parent) => {
                let _ = EnumChildWindows(Some(parent), Some(add), list);
            }
        }
    }
    windows
}

fn thread_and_process(window: HWND) -> (u32, u32) {
    let mut process = 0;
    // SAFETY: the pointer is valid for writing.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    (thread, process)
}

/// The process and program that a window really belongs to.
pub(crate) fn app_of(window: HWND) -> Option<(u32, AppId)> {
    let (_, process) = thread_and_process(window);
    let app = program_name(process)?;
    if app.as_str() != FRAME_HOST {
        return Some((process, app));
    }
    list_windows(Some(window)).into_iter().find_map(|child| {
        let (_, inner) = thread_and_process(child);
        (inner != process).then(|| Some((inner, program_name(inner)?)))?
    })
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: we opened the handle and close it once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open(process: u32) -> Option<OwnedHandle> {
    // SAFETY: takes plain values and returns a handle that we own.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) }
        .ok()
        .map(OwnedHandle)
}

fn program_name(process: u32) -> Option<AppId> {
    let path = program_path(process)?;
    path.rsplit('\\').next().map(AppId::new)
}

pub(crate) fn program_path(process: u32) -> Option<String> {
    let process = open(process)?;
    let mut buffer = [0_u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the pointer and length describe `buffer`.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(buffer.get(..length as usize)?))
}

/// The id of an app from the Store. `None` for all others.
pub(crate) fn store_id(process: u32) -> Option<String> {
    let process = open(process)?;
    let mut buffer = [0_u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: the pointer and length describe `buffer`.
    unsafe { GetApplicationUserModelId(process.0, &mut length, Some(PWSTR(buffer.as_mut_ptr()))) }
        .ok()
        .ok()?;
    let length = (length as usize).checked_sub(1)?;
    Some(String::from_utf16_lossy(buffer.get(..length)?))
}

/// The middle of a window, in physical pixels.
pub(crate) fn middle_of(window: HWND) -> Option<POINT> {
    let mut area = RECT::default();
    // SAFETY: the pointer is valid for writing. A bad handle gives an error.
    unsafe { GetWindowRect(window, &mut area) }.ok()?;
    Some(POINT {
        x: area.left + (area.right - area.left) / 2,
        y: area.top + (area.bottom - area.top) / 2,
    })
}

/// The part of a window that is on its display, without the shadow.
pub(crate) fn visible_area(window: HWND) -> Option<ScreenRect> {
    let mut area = RECT::default();
    let mut display = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the pointers are valid for writing, and the sizes are right.
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut area).cast(),
            size_of::<RECT>() as u32,
        )
        .ok()?;
        GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            &mut display,
        )
        .ok()
        .ok()?;
    }
    let display = display.rcMonitor;
    let (left, top) = (area.left.max(display.left), area.top.max(display.top));
    let width = area.right.min(display.right) - left;
    let height = area.bottom.min(display.bottom) - top;
    Some(ScreenRect {
        left,
        top,
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
    })
}

/// Whether the window is minimised.
pub(crate) fn is_minimised(window: HWND) -> bool {
    // SAFETY: takes a handle and allows any value.
    unsafe { IsIconic(window).as_bool() }
}

/// The window in front, or an invalid handle.
pub(crate) fn in_front() -> HWND {
    // SAFETY: takes nothing and returns a handle, or null.
    unsafe { GetForegroundWindow() }
}

/// The windows that a person would switch between, also the minimised ones.
pub(crate) fn list_apps() -> Vec<HWND> {
    let mut windows = list_windows(None);
    windows.retain(|&w| {
        // SAFETY: these calls take a handle and allow any value.
        let is_minimised = unsafe { IsIconic(w).as_bool() && IsWindowVisible(w).as_bool() };
        (is_shown(w) || is_minimised) && !is_tool(w) && !title_of(w).is_empty()
    });
    windows
}

/// Asks Windows to put a window in front. It may refuse, so look afterwards.
pub(crate) fn bring_in_front(window: HWND) {
    // SAFETY: these calls take a handle and allow any value.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
}

pub(crate) fn title_of(window: HWND) -> String {
    let mut buffer = [0_u16; 512];
    // SAFETY: the slice is valid for writing. Windows reads the title from its
    // own copy, so a frozen app cannot block this.
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Windows silently drops our input to a process with more rights than ours.
fn integrity_of(process: u32) -> Integrity {
    // SAFETY: a constant that needs no closing.
    let own = level(unsafe { GetCurrentProcess() });
    let other = open(process).and_then(|p| level(p.0));
    match (own, other) {
        (Some(own), Some(other)) if other <= own => Integrity::Normal,
        (Some(_), Some(_)) => Integrity::Elevated,
        _ => Integrity::Unknown,
    }
}

fn level(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    // SAFETY: the pointer is valid for writing. On success we own the token.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    let token = OwnedHandle(token);
    // Room for the label and its identifier, aligned for the pointer inside.
    let mut buffer = [0_u64; 16];
    let mut length = 0;
    // SAFETY: the pointer and size describe `buffer`. On success it starts with
    // a TOKEN_MANDATORY_LABEL whose identifier is inside the same buffer, and
    // an identifier always has at least one part.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut length,
        )
        .ok()?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, last))
    }
}
