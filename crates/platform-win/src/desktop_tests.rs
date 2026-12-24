//! Tests that press real keys. They are ignored by default, because nobody may
//! touch the keyboard or mouse while they run:
//!
//! `cargo test -p skymitt-platform-win -- --ignored --test-threads=1 --nocapture`
//!
//! Every key goes to a small window of our own. A test fails before pressing
//! anything if that window is not in front.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOD_ALT, MOD_CONTROL, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEINPUT, RegisterHotKey, UnregisterHotKey,
    VIRTUAL_KEY, VK_A, VK_C, VK_CONTROL, VK_ESCAPE, VK_F13, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_Q,
    VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetForegroundWindow,
    GetMessageW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOW, SetCursorPos,
    SetForegroundWindow, ShowWindow, WINDOW_STYLE, WM_APP, WM_KEYDOWN, WNDCLASSW, WS_CAPTION,
    WS_EX_TOPMOST, WS_VISIBLE,
};
use windows::core::w;

use crate::inject::{TAG, send, send_key};
use crate::watch::is_down;
use crate::{BeginError, HookDead, InputWatch, StartError};

const WM_END: u32 = WM_APP + 2;
const PATIENCE: Duration = Duration::from_secs(2);

/// Only one test may use the desktop at a time.
static DESKTOP: Mutex<()> = Mutex::new(());

/// Our own window, in front of everything, that reports the keys it receives.
pub(crate) struct TestWindow {
    handle: isize,
    keys: Receiver<u16>,
    thread: Option<JoinHandle<()>>,
    cursor: POINT,
    _desktop: std::sync::MutexGuard<'static, ()>,
}

impl TestWindow {
    pub(crate) fn open() -> Self {
        let desktop = DESKTOP
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut cursor = POINT::default();
        // SAFETY: `cursor` is valid for writing.
        unsafe { GetCursorPos(&mut cursor) }.expect("a desktop that is not locked");
        let (send_handle, handle) = mpsc::channel();
        let (send_key, keys) = mpsc::channel();
        let thread = thread::spawn(move || window_thread(&send_handle, &send_key));
        let window = Self {
            handle: handle.recv().expect("a window"),
            keys,
            thread: Some(thread),
            cursor,
            _desktop: desktop,
        };
        window.bring_to_front();
        window
    }

    fn bring_to_front(&self) {
        // SAFETY: a plain call with our own window.
        let _ = unsafe { SetForegroundWindow(HWND(self.handle as _)) };
        thread::sleep(Duration::from_millis(100));
        if !self.is_in_front() {
            // Windows may refuse the call above, but never a click.
            move_cursor(300, 260);
            send_mouse(MOUSEEVENTF_LEFTDOWN, 0, TAG);
            send_mouse(MOUSEEVENTF_LEFTUP, 0, TAG);
            thread::sleep(Duration::from_millis(200));
        }
        self.assert_in_front();
    }

    fn is_in_front(&self) -> bool {
        // SAFETY: takes nothing and returns a handle that we only compare.
        unsafe { GetForegroundWindow() }.0 as isize == self.handle
    }

    fn assert_in_front(&self) {
        assert!(
            self.is_in_front(),
            "the test window is not in front, so no keys were pressed"
        );
    }

    /// Acts as the user: the event has no tag.
    fn user(&self, vk: VIRTUAL_KEY, down: bool) {
        self.assert_in_front();
        assert!(send_key(vk, down, 0), "Windows refused a key");
    }

    fn user_chord(&self, keys: &[VIRTUAL_KEY]) {
        for vk in keys {
            self.user(*vk, true);
        }
        for vk in keys.iter().rev() {
            self.user(*vk, false);
        }
    }

    /// The keys that reached the window so far. Call it only while idle,
    /// because it presses F13 to mark the end.
    fn received(&self) -> Vec<u16> {
        self.user_chord(&[VK_F13]);
        let mut seen = Vec::new();
        loop {
            match self.keys.recv_timeout(PATIENCE).expect("the F13 marker") {
                vk if vk == VK_F13.0 => return seen,
                vk => seen.push(vk),
            }
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // Also after a failed test: leave no key held down.
        for vk in [VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_C, VK_Q, VK_A] {
            if is_down(vk.0) {
                send_key(vk, false, TAG);
            }
        }
        move_cursor(self.cursor.x, self.cursor.y);
        // SAFETY: our own window. If it is already gone this is an error.
        let _ = unsafe { PostMessageW(Some(HWND(self.handle as _)), WM_END, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn window_thread(handle: &mpsc::Sender<isize>, keys: &mpsc::Sender<u16>) {
    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        // SAFETY: passes on exactly what Windows gave us.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
    // SAFETY: the class and the strings are static, the procedure has the
    // required signature, and the message loop runs on the creating thread.
    unsafe {
        let module = GetModuleHandleW(None).expect("our own module").into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module,
            lpszClassName: w!("skymitt-test"),
            ..Default::default()
        };
        // Fails when an earlier test registered it, which is fine.
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            class.lpszClassName,
            w!("skymitt test: please do not touch the keyboard"),
            WINDOW_STYLE(WS_CAPTION.0 | WS_VISIBLE.0),
            100,
            160,
            460,
            180,
            None,
            None,
            Some(module),
            None,
        )
        .expect("a window");
        let _ = ShowWindow(window, SW_SHOW);
        handle.send(window.0 as isize).expect("the test waits");
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            match message.message {
                WM_KEYDOWN => {
                    let _ = keys.send(message.wParam.0 as u16);
                }
                WM_END => PostQuitMessage(0),
                _ => {
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

fn send_mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, tag: usize) {
    assert!(send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dwFlags: flags,
                dwExtraInfo: tag,
                ..Default::default()
            },
        },
    }));
}

fn move_cursor(x: i32, y: i32) {
    // SAFETY: takes plain values.
    let _ = unsafe { SetCursorPos(x, y) };
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "timed out: {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore = "presses real keys"]
fn ctrl_c_copies_while_idle_and_only_stops_while_working() {
    let window = TestWindow::open();
    let watch = InputWatch::start().expect("the watch starts");
    let ctrl = VK_CONTROL.0;

    window.user_chord(&[VK_LCONTROL, VK_C]);
    assert_eq!(window.received(), [ctrl, VK_C.0], "idle: copy as normal");

    let run = watch.begin_run().expect("the hook is alive");
    window.user_chord(&[VK_LCONTROL, VK_C]);
    wait_until("the stop", || !run.is_live());
    assert_eq!(window.received(), [ctrl], "working: the C is hidden");

    window.user_chord(&[VK_LCONTROL, VK_C]);
    assert_eq!(window.received(), [ctrl, VK_C.0], "then copy again");
}

#[test]
#[ignore = "presses real keys"]
fn the_agents_own_ctrl_c_does_not_stop_it() {
    let window = TestWindow::open();
    let watch = InputWatch::start().expect("the watch starts");
    let run = watch.begin_run().expect("the hook is alive");
    window.assert_in_front();
    for (vk, down) in [
        (VK_LCONTROL, true),
        (VK_C, true),
        (VK_C, false),
        (VK_LCONTROL, false),
    ] {
        assert!(watch.injector().key(vk, down));
    }
    watch.verify_hook().expect("the hook has seen all of it");
    assert!(run.is_live());
    drop(run);
    assert_eq!(window.received(), [VK_CONTROL.0, VK_C.0]);
}

#[test]
#[ignore = "presses real keys"]
fn any_key_or_click_stops_but_jitter_does_not() {
    let window = TestWindow::open();
    let watch = InputWatch::start().expect("the watch starts");

    let run = watch.begin_run().expect("the hook is alive");
    window.user_chord(&[VK_ESCAPE]);
    wait_until("the stop by Esc", || !run.is_live());

    move_cursor(300, 260);
    let run = watch.begin_run().expect("the hook is alive");
    send_mouse(MOUSEEVENTF_MOVE, 2, 0);
    watch.verify_hook().expect("the hook has seen it");
    assert!(run.is_live(), "jitter");
    window.assert_in_front();
    send_mouse(MOUSEEVENTF_LEFTDOWN, 0, 0);
    send_mouse(MOUSEEVENTF_LEFTUP, 0, 0);
    wait_until("the stop by a click", || !run.is_live());

    let run = watch.begin_run().expect("the hook is alive");
    for _ in 0..20 {
        send_mouse(MOUSEEVENTF_MOVE, 5, 0);
    }
    wait_until("the stop by a real move", || !run.is_live());
}

#[test]
#[ignore = "presses real keys"]
fn without_the_hook_nothing_starts_and_the_backup_key_still_stops() {
    let window = TestWindow::open();
    let watch = InputWatch::start().expect("the watch starts");
    let run = watch.begin_run().expect("the hook is alive");

    watch.remove_hooks_for_test();
    thread::sleep(Duration::from_millis(100));
    window.user_chord(&[VK_A]);
    thread::sleep(Duration::from_millis(100));
    assert!(run.is_live(), "the hook is really gone");

    window.user_chord(&[VK_LCONTROL, VK_LMENU, VK_Q]);
    wait_until("the stop by Ctrl+Alt+Q", || !run.is_live());

    assert_eq!(
        watch.begin_run().err(),
        Some(BeginError::HookDead(HookDead))
    );
}

#[test]
#[ignore = "presses real keys"]
fn a_dead_hook_ends_the_task() {
    let _window = TestWindow::open();
    let watch = InputWatch::start().expect("the watch starts");
    let run = watch.begin_run().expect("the hook is alive");
    watch.remove_hooks_for_test();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(watch.verify_hook(), Err(HookDead));
    assert!(!run.is_live());
}

#[test]
#[ignore = "presses real keys"]
fn refuses_to_start_when_the_backup_key_is_taken() {
    let _desktop = DESKTOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: plain values, and the key is given back on the same thread.
    unsafe { RegisterHotKey(None, 7, MOD_CONTROL | MOD_ALT, VK_Q.0.into()) }.expect("free");
    let result = InputWatch::start();
    // SAFETY: as above.
    unsafe { UnregisterHotKey(None, 7) }.expect("ours");
    assert_eq!(result.err(), Some(StartError::BackupHotkeyTaken));
    drop(InputWatch::start().expect("free again"));
}

#[test]
#[ignore = "presses real keys"]
fn dropping_the_watch_stops_the_task_and_releases_keys() {
    let window = TestWindow::open();
    let watch = InputWatch::start().expect("the watch starts");
    window.assert_in_front();
    assert!(watch.injector().key(VK_LSHIFT, true));
    wait_until("Shift held", || is_down(VK_SHIFT.0));
    watch.release_all();
    wait_until("Shift released", || !is_down(VK_SHIFT.0));

    assert!(watch.injector().key(VK_LSHIFT, true));
    wait_until("Shift held", || is_down(VK_SHIFT.0));
    let run = watch.begin_run().expect("the hook is alive");
    drop(watch);
    assert!(!run.is_live());
    wait_until("Shift released", || !is_down(VK_SHIFT.0));
}

/// The safety promise of M1: no input event later than 50 ms after the key
/// press, over 100 trials. Repeated with every processor core busy.
#[test]
#[ignore = "presses real keys"]
fn no_input_later_than_50_ms_after_ctrl_c() {
    let window = TestWindow::open();
    let watch = InputWatch::start().expect("the watch starts");
    for busy in [false, true] {
        let done = AtomicBool::new(false);
        let mut delays = Vec::new();
        thread::scope(|scope| {
            if busy {
                let cores = thread::available_parallelism().map_or(4, usize::from);
                for _ in 0..cores {
                    scope.spawn(|| {
                        while !done.load(Ordering::Relaxed) {
                            std::hint::spin_loop();
                        }
                    });
                }
            }
            // Ends the busy threads even if an assertion below fails.
            let _finish = Finish(&done);
            for _ in 0..100 {
                delays.push(delay_of_one_stop(&window, &watch));
            }
        });
        delays.sort();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        println!(
            "stop delay, {}: median {:.2} ms, p95 {:.2} ms, worst {:.2} ms, {} trials",
            if busy { "all cores busy" } else { "quiet" },
            ms(delays[50]),
            ms(delays[95]),
            ms(delays[99]),
            delays.len(),
        );
        assert!(delays[99] < Duration::from_millis(50));
    }
}

struct Finish<'a>(&'a AtomicBool);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Time from pressing Ctrl+C to the agent's last input event.
fn delay_of_one_stop(window: &TestWindow, watch: &InputWatch) -> Duration {
    let run = watch.begin_run().expect("the hook is alive");
    let sent = AtomicU32::new(0);
    thread::scope(|scope| {
        let agent = scope.spawn(|| {
            let mut last = Instant::now();
            // The same check that the executor makes before every batch.
            while run.is_live() {
                watch.injector().ping();
                last = Instant::now();
                sent.fetch_add(1, Ordering::Relaxed);
            }
            last
        });
        // On a busy computer the thread may need a while to begin.
        wait_until("the agent to send input", || {
            sent.load(Ordering::Relaxed) >= 10
        });
        let pressed = Instant::now();
        window.user(VK_LCONTROL, true);
        window.user(VK_C, true);
        let last = agent.join().expect("the agent thread");
        window.user(VK_C, false);
        window.user(VK_LCONTROL, false);
        last.saturating_duration_since(pressed)
    })
}
