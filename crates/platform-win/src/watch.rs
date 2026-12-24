//! Watches the real keyboard and mouse, and stops the agent.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use skymitt_core::{Run, StopToken};
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, VK_CONTROL, VK_LWIN,
    VK_MENU, VK_Q, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_UP, MSG,
    MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_HOTKEY, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONUP,
    WM_XBUTTONUP,
};

use crate::filter::{Fate, Filter, Held};
use crate::inject::{Injector, TAG};
use crate::pause::{Pause, Paused, Rest};

const BACKUP_HOTKEY_ID: i32 = 1;

/// How long our own test event may take to reach the hook.
const PING_LIMIT: Duration = Duration::from_millis(200);

/// Tells the watching thread to drop its hooks, as Windows does to a slow one.
#[cfg(test)]
const WM_TEST_REMOVE_HOOKS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    #[error("Windows did not allow watching the keyboard and mouse")]
    Hook,
    #[error("the backup stop key Ctrl+Alt+Q is used by another program")]
    BackupHotkeyTaken,
    #[error("the thread that watches the keyboard could not start")]
    Thread,
}

/// The stop key would not work, so the agent must not act.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the stop key is not working")]
pub struct HookDead;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BeginError {
    #[error(transparent)]
    HookDead(#[from] HookDead),
    #[error("a task is already running")]
    AlreadyRunning,
}

/// Stops the agent on Ctrl+C, on any other input by the user, and on
/// Ctrl+Alt+Q, which does not depend on the hook.
///
/// Owns the stop token, so a task can only begin while the stop key works.
/// Dropping it ends the current task and releases every key that we hold.
#[derive(Debug)]
pub struct InputWatch {
    token: StopToken,
    injector: Arc<Injector>,
    pause: Arc<Pause>,
    own_events: Arc<AtomicU64>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

/// Whose mouse it is at this moment.
#[derive(Debug, Clone)]
pub(crate) struct Owner {
    token: StopToken,
    pause: Arc<Pause>,
}

impl Owner {
    /// Always false without the stop key, because the watch stops the task when
    /// it ends.
    pub(crate) fn is_agent(&self, now: Instant) -> bool {
        self.token.is_working() && !self.pause.is_asking() && !self.pause.has_hand(now)
    }
}

impl InputWatch {
    pub fn start() -> Result<Self, StartError> {
        let token = StopToken::new();
        let pause = Arc::new(Pause::new());
        let own_events = Arc::new(AtomicU64::new(0));
        let (ready, started) = mpsc::channel();
        let state = HookState {
            filter: Filter::new(token.clone(), pause.clone()),
            own_events: own_events.clone(),
        };
        let thread_token = token.clone();
        let thread = thread::Builder::new()
            .name("input-watch".into())
            .spawn(move || {
                watch(state, &thread_token, &ready);
                // Without this thread there is no stop key.
                thread_token.stop();
            })
            .map_err(|_| StartError::Thread)?;
        let thread_id = started.recv().map_err(|_| StartError::Thread)??;
        Ok(Self {
            token,
            injector: Arc::default(),
            pause,
            own_events,
            thread_id,
            thread: Some(thread),
        })
    }

    /// Starts a task, after proving that the stop key works.
    pub fn begin_run(&self) -> Result<Run, BeginError> {
        self.verify_hook()?;
        self.token.begin_run().ok_or(BeginError::AlreadyRunning)
    }

    /// Windows removes a slow hook without telling anyone. Sends a harmless
    /// event and checks that the hook sees it. If it does not, ends the task.
    ///
    /// Call this before every action.
    pub fn verify_hook(&self) -> Result<(), HookDead> {
        let before = self.own_events.load(Ordering::SeqCst);
        let sent = Instant::now();
        if self.injector.ping() {
            while sent.elapsed() < PING_LIMIT {
                if self.own_events.load(Ordering::SeqCst) != before {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
        self.token.stop();
        Err(HookDead)
    }

    pub fn stop(&self) {
        self.token.stop();
    }

    /// Lets the user read and answer a question. See [`Pause`].
    pub(crate) fn pause(&self) -> Paused<'_> {
        self.pause.begin()
    }

    /// Lets the user use the computer while the agent does nothing. Drop the
    /// result before the next action.
    pub fn rest(&self) -> Rest {
        Rest::begin(self.pause.clone())
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.pause.is_open()
    }

    /// Tells the overlay when the user's own pointer is not needed.
    pub(crate) fn owner(&self) -> Owner {
        Owner {
            token: self.token.clone(),
            pause: self.pause.clone(),
        }
    }

    pub fn is_working(&self) -> bool {
        self.token.is_working()
    }

    /// Releases every key that we hold down.
    pub fn release_all(&self) {
        self.injector.release_all();
    }

    pub(crate) fn injector(&self) -> &Arc<Injector> {
        &self.injector
    }

    #[cfg(test)]
    pub(crate) fn remove_hooks_for_test(&self) {
        self.post(WM_TEST_REMOVE_HOOKS);
    }

    fn post(&self, message: u32) {
        // SAFETY: takes plain values. A thread that has ended gives an error.
        let _ = unsafe { PostThreadMessageW(self.thread_id, message, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for InputWatch {
    fn drop(&mut self) {
        self.token.stop();
        self.injector.release_all();
        self.post(WM_QUIT);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct HookState {
    filter: Filter,
    own_events: Arc<AtomicU64>,
}

thread_local! {
    /// Windows calls a low-level hook on the thread that installed it, so the
    /// hook finds its state here and needs no lock.
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

/// Runs on its own thread until it receives `WM_QUIT`.
fn watch(state: HookState, token: &StopToken, ready: &mpsc::Sender<Result<u32, StartError>>) {
    STATE.set(Some(state));
    let hooks = match install() {
        Ok(hooks) => hooks,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    // SAFETY: both calls only concern the current thread. Failing to raise the
    // priority is harmless, it only helps the stop key on a busy computer.
    let thread_id = unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        GetCurrentThreadId()
    };
    let _ = ready.send(Ok(thread_id));

    let mut message = MSG::default();
    #[cfg(test)]
    let mut hooks = Some(hooks);
    #[cfg(not(test))]
    let _hooks = hooks;
    // SAFETY: `message` is valid for writing. The result is 0 for WM_QUIT and
    // -1 for an error, and both end the loop.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.message == WM_HOTKEY {
            token.stop();
        }
        #[cfg(test)]
        if message.message == WM_TEST_REMOVE_HOOKS {
            hooks = None;
        }
    }
    #[cfg(test)]
    drop(hooks);
}

/// Removes the hook when dropped. The hotkey goes away with its thread.
struct Hook(HHOOK);

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: the handle came from SetWindowsHookExW and is used once.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

fn install() -> Result<[Hook; 2], StartError> {
    // SAFETY: takes plain values. With no window, WM_HOTKEY comes to this
    // thread's message loop.
    unsafe {
        RegisterHotKey(
            None,
            BACKUP_HOTKEY_ID,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_Q.0.into(),
        )
    }
    .map_err(|_| StartError::BackupHotkeyTaken)?;
    // SAFETY: both callbacks have the required signature and live as long as
    // the program, and so does the handle of our own module.
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None).map_err(|_| StartError::Hook)?.into();
        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module), 0)
            .map(Hook)
            .map_err(|_| StartError::Hook)?;
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(module), 0)
            .map(Hook)
            .map_err(|_| StartError::Hook)?;
        Ok([keyboard, mouse])
    }
}

fn with_state(act: impl FnOnce(&mut HookState) -> Fate) -> Fate {
    STATE.with_borrow_mut(|state| state.as_mut().map_or(Fate::Pass, act))
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, Windows passes a valid KBDLLHOOKSTRUCT that
        // lives until this function returns.
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let fate = with_state(|state| {
            if event.dwExtraInfo == TAG {
                state.own_events.fetch_add(1, Ordering::SeqCst);
                return Fate::Pass;
            }
            let down = !event.flags.contains(LLKHF_UP);
            let is_real = !event.flags.contains(LLKHF_INJECTED);
            state
                .filter
                .key(event.vkCode, down, held_modifiers(), is_real)
        });
        if fate == Fate::Swallow {
            return LRESULT(1);
        }
    }
    // SAFETY: passes on exactly what we were given.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, Windows passes a valid MSLLHOOKSTRUCT that
        // lives until this function returns.
        let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let position = (event.pt.x, event.pt.y);
        with_state(|state| {
            let ours = event.dwExtraInfo == TAG;
            if ours {
                state.own_events.fetch_add(1, Ordering::SeqCst);
            }
            match wparam.0 as u32 {
                WM_MOUSEMOVE if ours => state.filter.own_mouse_move(position),
                WM_MOUSEMOVE => {
                    state
                        .filter
                        .mouse_moved(position, event.time, Instant::now());
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {}
                _ if ours => {}
                _ => state.filter.mouse_used(),
            }
            Fate::Pass
        });
    }
    // SAFETY: passes on exactly what we were given.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn held_modifiers() -> Held {
    Held {
        ctrl: is_down(VK_CONTROL.0),
        shift: is_down(VK_SHIFT.0),
        other: [VK_MENU, VK_LWIN, VK_RWIN].iter().any(|vk| is_down(vk.0)),
    }
}

pub(crate) fn is_down(vk: u16) -> bool {
    // SAFETY: takes a plain value. The top bit, the sign, means "held now".
    unsafe { GetAsyncKeyState(vk.into()) < 0 }
}
