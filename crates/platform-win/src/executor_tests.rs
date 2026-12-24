//! Tests that click and type for real, in a small window of our own in a second
//! process. Many change something between the snapshot and the action. Ignored
//! by default, because nobody may touch the keyboard or mouse while they run.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{
    Action, Apps, Assessment, AuthorizedAction, Beat, Button, Click, ConfirmedBy, Direction,
    Element, Expected, Gate, InputSink, Key, KeyCombo, Modifiers, NotLive, Outcome, Play,
    PrivateText, Proposal, ResponseState, Risk, RiskClassifier, Role, Scope, ScreenPoint, Sight,
    Spot, UiSnapshot, UiTree, Verdict, WindowInfo,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ActivateKeyboardLayout, EnableWindow, GetKeyboardLayout, GetKeyboardLayoutList,
    KLF_SETFORPROCESS, SetFocus, VK_ESCAPE, VK_LBUTTON, VK_LSHIFT, VK_W, VK_X,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_PASSWORD, ES_UPPERCASE, ES_WANTRETURN,
    GetCursorPos, GetDlgItem, GetMessageW, GetWindowRect, GetWindowThreadProcessId, HMENU, MB_OK,
    MSG, MessageBoxW, PostMessageW, RegisterClassW, SMTO_NORMAL, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageTimeoutW, SetCursorPos, SetTimer, SetWindowPos, SetWindowTextW,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_COMMAND, WM_GETTEXT, WM_SETTEXT,
    WM_TIMER, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_TOPMOST, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::desktop_tests::TestWindow;
use crate::inject::send_key;
use crate::reader_tests::{MODE, READY, Window, own_app};
use crate::watch::is_down;
use crate::{ActError, Check, Executor, HookDead, InputWatch, Problem, UiReader};

const SAVE: i32 = 1;
const REMEMBER: i32 = 3;
const TITLE: i32 = 4;
const NOTES: i32 = 5;
const SECRET: i32 = 6;
const DIALOG: i32 = 7;
/// A button that does nothing at all.
const IDLE: i32 = 8;
/// A field that changes what is typed.
const CODE: i32 = 9;
/// Shows which buttons were clicked.
const LOG: i32 = 100;
/// Changes all the time by itself.
const CLOCK: i32 = 101;

const WM_FOCUS: u32 = WM_APP + 1;
const WM_FREEZE: u32 = WM_APP + 2;
const WM_DESTROY_CHILD: u32 = WM_APP + 3;

/// The mode of the test window in which Notes has a scroll bar.
const SCROLLS: &str = "scrolls";
const FRENCH: usize = 0x040C;
/// Asks a text field for its first visible line.
const EM_GETFIRSTVISIBLELINE: u32 = 0x00CE;
/// Asks a text field what is selected.
const EM_GETSEL: u32 = 0x00B0;

/// Not a test. Does nothing unless a test below starts it as a second process.
#[test]
#[ignore = "only used by the other tests"]
fn the_target_window() {
    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let id = wparam.0 as i32 & 0xFFFF;
        // SAFETY: plain calls with our own windows, on their own thread.
        unsafe {
            match message {
                WM_COMMAND if wparam.0 >> 16 == 0 && id == DIALOG => {
                    MessageBoxW(Some(window), w!("Sure?"), w!("A dialog"), MB_OK);
                }
                WM_COMMAND if id == IDLE => {}
                WM_TIMER => {
                    static TICKS: AtomicU32 = AtomicU32::new(0);
                    let now = format!("clock {}", TICKS.fetch_add(1, Ordering::Relaxed));
                    let clock = GetDlgItem(Some(window), CLOCK).expect("the clock");
                    let _ = SetWindowTextW(clock, &HSTRING::from(now));
                }
                WM_COMMAND if wparam.0 >> 16 == 0 && id != 0 => {
                    let clicked = text(window, LOG) + &text(window, id) + ";";
                    let log = GetDlgItem(Some(window), LOG).expect("the log");
                    let _ = SetWindowTextW(log, &HSTRING::from(clicked));
                }
                WM_FOCUS => {
                    let _ = SetFocus(GetDlgItem(Some(window), id).ok());
                }
                WM_FREEZE => thread::sleep(Duration::from_secs(2)),
                WM_DESTROY_CHILD => {
                    let _ = DestroyWindow(GetDlgItem(Some(window), id).expect("a control"));
                }
                _ => return DefWindowProcW(window, message, wparam, lparam),
            }
        }
        LRESULT(0)
    }

    if std::env::var(MODE).is_err() {
        return;
    }
    // SAFETY: the strings are static, the procedure has the required signature,
    // and the message loop runs on the creating thread.
    unsafe {
        let mut layouts = [Default::default(); 16];
        let count = GetKeyboardLayoutList(Some(&mut layouts)) as usize;
        let french = layouts[..count]
            .iter()
            .find(|l| l.0 as usize & 0xFFFF == FRENCH);
        if let Some(french) = french {
            let _ = ActivateKeyboardLayout(*french, KLF_SETFORPROCESS);
        }

        let module = GetModuleHandleW(None).expect("our own module").into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module,
            lpszClassName: w!("skymitt-target"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let main = CreateWindowExW(
            WS_EX_TOPMOST,
            class.lpszClassName,
            w!("skymitt acting test: please do not touch anything"),
            WINDOW_STYLE(WS_CAPTION.0 | WS_VISIBLE.0),
            120,
            120,
            460,
            430,
            None,
            None,
            Some(module),
            None,
        )
        .expect("a window");
        let add = |class: PCWSTR, name: PCWSTR, style: i32, id: i32, x, y, height| {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                name,
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32),
                x,
                y,
                if x == 10 { 80 } else { 300 },
                height,
                Some(main),
                Some(HMENU(id as usize as _)),
                None,
                None,
            )
            .expect("a control")
        };
        let field = WS_BORDER.0 as i32 | WS_TABSTOP.0 as i32;
        let mut lines = ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN;
        // Without a scroll bar, a text field ignores the mouse wheel. With one,
        // the window takes longer to read, so only one test has it.
        if std::env::var(MODE).is_ok_and(|mode| mode == SCROLLS) {
            lines |= WS_VSCROLL.0 as i32;
        }
        add(w!("BUTTON"), w!("Save"), 0, SAVE, 100, 10, 25);
        add(w!("BUTTON"), w!("Open"), 0, DIALOG, 100, 40, 25);
        let check = BS_AUTOCHECKBOX;
        add(w!("BUTTON"), w!("Remember"), check, REMEMBER, 100, 70, 25);
        // The text before a field becomes its name.
        add(w!("STATIC"), w!("Title"), 0, 0, 10, 100, 25);
        let one_line = field | ES_AUTOHSCROLL;
        add(w!("EDIT"), w!(""), one_line, TITLE, 100, 100, 25);
        add(w!("STATIC"), w!("Notes"), 0, 0, 10, 130, 25);
        add(w!("EDIT"), w!(""), field | lines, NOTES, 100, 130, 80);
        add(w!("STATIC"), w!("Secret"), 0, 0, 10, 220, 25);
        let hidden = field | ES_PASSWORD;
        add(w!("EDIT"), w!(""), hidden, SECRET, 100, 220, 25);
        add(w!("BUTTON"), w!("Idle"), 0, IDLE, 100, 250, 25);
        add(w!("STATIC"), w!("Code"), 0, 0, 10, 280, 25);
        let capitals = one_line | ES_UPPERCASE;
        add(w!("EDIT"), w!(""), capitals, CODE, 100, 280, 25);
        add(w!("STATIC"), w!(""), 0, LOG, 100, 310, 25);
        add(w!("STATIC"), w!("clock"), 0, CLOCK, 100, 340, 25);
        SetTimer(Some(main), 1, 50, None);
        println!("{READY} {}", main.0 as isize);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn control(window: HWND, id: i32) -> HWND {
    // SAFETY: takes plain values.
    unsafe { GetDlgItem(Some(window), id) }.expect("a control")
}

/// The content of a control, also of another process.
fn text(window: HWND, id: i32) -> String {
    let mut buffer = vec![0_u16; 32_000];
    let mut length = 0_usize;
    // SAFETY: the pointer and length describe `buffer`.
    unsafe {
        SendMessageTimeoutW(
            control(window, id),
            WM_GETTEXT,
            WPARAM(buffer.len()),
            LPARAM(buffer.as_mut_ptr() as isize),
            SMTO_NORMAL,
            3_000,
            Some(&mut length),
        )
    };
    String::from_utf16_lossy(&buffer[..length])
}

struct NoExtraRules;

impl RiskClassifier for NoExtraRules {
    fn classify(&self, _: &Action, _: Option<&Element>, _: Option<&WindowInfo>) -> Assessment {
        Assessment::new(Risk::Low, "only the floor counts here")
    }
}

/// The agent without a model, and its window.
struct Stage {
    gate: Gate,
    sink: Executor,
    reader: Arc<UiReader>,
    watch: Arc<InputWatch>,
    window: Window,
    cursor: POINT,
}

impl Stage {
    fn open() -> Self {
        Self::open_after(|| {})
    }

    fn open_with_scroll_bar() -> Self {
        Self::open_in(SCROLLS, || {})
    }

    /// Runs `before` just before the task begins.
    fn open_after(before: impl FnOnce()) -> Self {
        Self::open_in("normal", before)
    }

    fn open_in(mode: &str, before: impl FnOnce()) -> Self {
        let mut cursor = POINT::default();
        // SAFETY: `cursor` is valid for writing.
        unsafe { GetCursorPos(&mut cursor) }.expect("a desktop that is not locked");
        let window = Window::open_test("executor_tests::the_target_window", mode);
        thread::sleep(Duration::from_millis(200));
        let watch = Arc::new(InputWatch::start().expect("the watch starts"));
        let reader = Arc::new(UiReader::start());
        before();
        let run = watch.begin_run().expect("the hook is alive");
        Self {
            gate: Gate::new(run, vec![own_app()], NoExtraRules),
            sink: Executor::new(watch.clone(), reader.clone()),
            reader,
            watch,
            window,
            cursor,
        }
    }

    /// As if the user gave a new command.
    fn begin_again(&mut self) {
        let run = self.watch.begin_run().expect("the hook is alive");
        self.gate = Gate::new(run, vec![own_app()], NoExtraRules);
    }

    fn look(&self) -> UiSnapshot {
        let read = || {
            self.reader
                .snapshot(Scope::App(own_app()), &Apps::Only(vec![own_app()]))
        };
        // Like the agent's loop, which also looks again for up to 5 seconds. On
        // battery, Windows can make the processor several times slower.
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            match read() {
                Ok(seen) if !seen.truncated => return seen,
                result if Instant::now() >= end => return result.expect("a readable window"),
                _ => thread::sleep(Duration::from_millis(150)),
            }
        }
    }

    /// Asks the gate. The test answers as the user would.
    fn allow(&self, seen: &UiSnapshot, action: Action) -> AuthorizedAction {
        let proposal = Proposal {
            snapshot: seen.id,
            action,
        };
        let now = Instant::now();
        match self
            .gate
            .review(proposal, seen, ResponseState::Complete, now)
        {
            Verdict::Allowed(action) => action,
            Verdict::NeedsApproval(question) => question
                .approve(ConfirmedBy::KeyPress, now)
                .expect("the task is running"),
            other => panic!("{other:?}"),
        }
    }

    fn act(&self, seen: &UiSnapshot, action: Action) -> Result<(), ActError> {
        self.sink.execute(self.allow(seen, action))
    }

    /// Acts and looks whether it worked.
    fn check(&self, seen: &UiSnapshot, action: Action, expected: Option<Expected>) -> Outcome {
        let allowed = Apps::Only(vec![own_app()]);
        let scope = Scope::App(own_app());
        let check = Check::new(&action, seen, expected, scope, &allowed);
        self.sink
            .execute_and_check(self.allow(seen, action), &check)
            .expect("the action itself")
    }

    /// Clicks into a field with the mouse, which also brings the window in
    /// front. Returns a new snapshot.
    fn enter(&self, name: &str) -> UiSnapshot {
        let seen = self.look();
        self.act(&seen, click(&seen, name, Click::Single))
            .expect("a click into the field");
        thread::sleep(Duration::from_millis(150));
        let seen = self.look();
        let focused = seen.elements.iter().find(|e| e.state.focused);
        assert_eq!(focused.expect("a focus").name.expose(), name);
        seen
    }

    fn text(&self, id: i32) -> String {
        text(self.window.handle(), id)
    }

    /// Waits until the app has handled all the keys.
    fn expect_text(&self, id: i32, expected: &str) {
        let start = Instant::now();
        while self.text(id) != expected && start.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(self.text(id), expected);
    }

    /// Waits for the app to handle its messages, then returns the log.
    fn log(&self) -> String {
        thread::sleep(Duration::from_millis(150));
        self.text(LOG)
    }

    fn post(&self, message: u32, id: i32) {
        let window = self.window.handle();
        // SAFETY: takes plain values.
        unsafe { PostMessageW(Some(window), message, WPARAM(id as usize), LPARAM(0)) }
            .expect("the window is open");
        thread::sleep(Duration::from_millis(100));
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.watch.stop();
        for vk in [VK_LSHIFT, VK_ESCAPE] {
            if is_down(vk.0) {
                send_key(vk, false, 0);
            }
        }
        // SAFETY: takes plain values.
        let _ = unsafe { SetCursorPos(self.cursor.x, self.cursor.y) };
    }
}

fn find<'a>(seen: &'a UiSnapshot, name: &str) -> &'a Element {
    seen.elements
        .iter()
        .find(|e| e.name.expose() == name && e.role != Role::Other)
        .unwrap_or_else(|| panic!("no {name:?}"))
}

fn click(seen: &UiSnapshot, name: &str, click: Click) -> Action {
    Action::ClickElement {
        id: find(seen, name).id,
        click,
    }
}

fn type_text(text: &str) -> Action {
    Action::TypeText {
        text: PrivateText::new(text),
    }
}

fn nothing(problem: Problem) -> Result<(), ActError> {
    Err(ActError {
        problem,
        may_have_acted: false,
    })
}

#[test]
#[ignore = "clicks and types"]
fn clicks_buttons_and_boxes() {
    let stage = Stage::open();
    let seen = stage.look();
    stage
        .act(&seen, click(&seen, "Save", Click::Single))
        .expect("a click");
    assert_eq!(stage.log(), "Save;");
    stage
        .act(&seen, click(&seen, "Remember", Click::Single))
        .expect("a click");
    assert_eq!(stage.log(), "Save;Remember;");
    // A double click uses the mouse.
    stage
        .act(&seen, click(&seen, "Save", Click::Double))
        .expect("a click");
    assert_eq!(stage.log(), "Save;Remember;Save;Save;");
}

#[test]
#[ignore = "clicks and types"]
fn types_accents_under_the_french_layout() {
    let stage = Stage::open();
    // SAFETY: take plain values.
    let layout =
        unsafe { GetKeyboardLayout(GetWindowThreadProcessId(stage.window.handle(), None)) };
    let is_french = layout.0 as usize & 0xFFFF == FRENCH;
    assert!(is_french, "add French to the keyboard layouts first");

    let sample = "Élève, où ça ? «Çà et là» œuvre, 100 € @ 5% ~ {x} 😀👍🏽 azerty QWERTY!";
    let seen = stage.enter("Title");
    let start = Instant::now();
    stage.act(&seen, type_text(sample)).expect("typing");
    println!(
        "typed {} characters in {:?}",
        sample.chars().count(),
        start.elapsed()
    );
    stage.expect_text(TITLE, sample);

    // Select everything before the cursor, then replace it.
    let seen = stage.look();
    let select = Action::Press(KeyCombo {
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        key: Key::Home,
    });
    stage.act(&seen, select).expect("Shift+Home");
    let seen = stage.look();
    stage.act(&seen, type_text("été")).expect("typing");
    stage.expect_text(TITLE, "été");

    let seen = stage.enter("Notes");
    stage.act(&seen, type_text("un\ndeux")).expect("typing");
    stage.expect_text(NOTES, "un\r\ndeux");
}

#[test]
#[ignore = "clicks and types"]
fn sets_the_whole_text_of_a_field() {
    let stage = Stage::open();
    for sample in ["premier", "L'été à Orléans"] {
        let seen = stage.look();
        let id = find(&seen, "Title").id;
        let text = PrivateText::new(sample);
        stage
            .act(&seen, Action::SetText { id, text })
            .expect("a new text");
        assert_eq!(stage.text(TITLE), sample);
    }
}

#[test]
#[ignore = "clicks and types"]
fn scrolls_with_the_mouse_wheel() {
    let stage = Stage::open_with_scroll_bar();
    let seen = stage.look();
    let lines: String = (1..=40).map(|n| format!("line {n}\r\n")).collect();
    let id = find(&seen, "Notes").id;
    let text = PrivateText::new(lines);
    stage
        .act(&seen, Action::SetText { id, text })
        .expect("a text");
    let first_line = || {
        let mut line = 0_usize;
        // SAFETY: takes plain values and writes the answer into `line`.
        unsafe {
            SendMessageTimeoutW(
                control(stage.window.handle(), NOTES),
                EM_GETFIRSTVISIBLELINE,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                3_000,
                Some(&mut line),
            )
        };
        line
    };
    let before = first_line();
    let seen = stage.look();
    let scroll = |direction| Action::Scroll {
        at: Some(find(&seen, "Notes").id),
        direction,
        steps: 2,
    };
    stage.act(&seen, scroll(Direction::Down)).expect("a scroll");
    thread::sleep(Duration::from_millis(150));
    let after = first_line();
    assert!(after > before, "from line {before} to {after}");
    stage.act(&seen, scroll(Direction::Up)).expect("a scroll");
    thread::sleep(Duration::from_millis(150));
    assert_eq!(first_line(), before);
    // Nothing is named, so it is the middle of the window, which is in Notes.
    let seen = stage.look();
    let anywhere = Action::Scroll {
        at: None,
        direction: Direction::Down,
        steps: 1,
    };
    stage.act(&seen, anywhere).expect("a scroll");
    thread::sleep(Duration::from_millis(150));
    assert!(first_line() > before);
}

/// The first and last selected character of the title.
fn selection(stage: &Stage) -> (usize, usize) {
    let mut found = 0_usize;
    // SAFETY: takes plain values and writes the answer into `found`.
    unsafe {
        SendMessageTimeoutW(
            control(stage.window.handle(), TITLE),
            EM_GETSEL,
            WPARAM(0),
            LPARAM(0),
            SMTO_NORMAL,
            3_000,
            Some(&mut found),
        )
    };
    (found & 0xFFFF, found >> 16 & 0xFFFF)
}

#[test]
#[ignore = "clicks and types"]
fn drags_and_never_keeps_the_button_down() {
    let stage = Stage::open();
    let seen = stage.look();
    let id = find(&seen, "Title").id;
    let text = PrivateText::new("a long title that fills the whole field, and more than that");
    stage
        .act(&seen, Action::SetText { id, text })
        .expect("a text");

    let seen = stage.look();
    let place = |name| find(&seen, name).id;
    let hover = Action::Hover { id: place("Save") };
    stage.act(&seen, hover).expect("a mouse move");
    assert_eq!(stage.log(), "", "pointing is not clicking");

    // Dragging in a text field selects the text. The label is on its left.
    let label = seen
        .elements
        .iter()
        .find(|e| e.role == Role::Other && e.name.expose() == "Notes")
        .expect("the label");
    let drag = || Action::Drag {
        id: place("Title"),
        onto: label.id,
    };
    stage.act(&seen, drag()).expect("a drag");
    thread::sleep(Duration::from_millis(100));
    let (start, end) = selection(&stage);
    assert!(end > start, "selected from {start} to {end}");
    assert!(!is_down(VK_LBUTTON.0), "the button is up again");

    // A stop in the middle of it.
    let action = stage.allow(&seen, drag());
    let watch = stage.watch.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        watch.stop();
    });
    let result = stage.sink.execute(action);
    stopper.join().expect("no panic");
    assert!(result.is_err(), "it was stopped");
    thread::sleep(Duration::from_millis(50));
    assert!(!is_down(VK_LBUTTON.0), "a stop lets go of the button");
}

fn middle(seen: &UiSnapshot, name: &str) -> ScreenPoint {
    let area = find(seen, name).bounds;
    ScreenPoint {
        x: area.left + area.width as i32 / 2,
        y: area.top + area.height as i32 / 2,
    }
}

fn beat(keys: &str, millis: u64) -> Beat {
    Beat {
        keys: keys.chars().map(Key::Char).collect(),
        time: Duration::from_millis(millis),
        ..Beat::default()
    }
}

fn play(at: Option<ScreenPoint>, beats: Vec<Beat>) -> Action {
    Action::Play(Play {
        at: at.map(Into::into),
        beats,
    })
}

/// The AI can point at something that the snapshot missed, so the gate could
/// not judge it. It could be a delete button.
#[test]
#[ignore = "clicks and types"]
fn a_place_is_only_clicked_if_the_gate_knew_what_is_there() {
    let stage = Stage::open();
    let seen = stage.look();
    let click_on = |name| Action::ClickAt {
        spot: Spot {
            point: middle(&seen, name),
            // A harmless name from the AI must not open the way.
            label: Some(PrivateText::new("Play")),
        },
        click: Click::Single,
    };
    stage.act(&seen, click_on("Save")).expect("a click");
    assert_eq!(stage.log(), "Save;");

    let mut partial = seen.clone();
    let secret = seen
        .elements
        .iter()
        .find(|e| e.state.is_password)
        .expect("a password field");
    let secret = secret.name.expose().to_owned();
    partial
        .elements
        .retain(|e| e.name.expose() != "Save" && !e.state.is_password);
    let result = stage.act(&partial, click_on("Save"));
    assert_eq!(result, nothing(Problem::Changed));
    let result = stage.act(&partial, click_on(&secret));
    assert_eq!(result, nothing(Problem::Password));
    let path = vec![middle(&seen, "Title"), middle(&seen, &secret)];
    let result = stage.act(
        &partial,
        Action::Stroke {
            path,
            button: Button::Left,
            label: None,
        },
    );
    assert_eq!(result, nothing(Problem::Password));
    assert_eq!(stage.log(), "Save;", "nothing else was clicked");
}

#[test]
#[ignore = "clicks and types"]
fn held_keys_go_up_at_the_end_and_at_a_stop() {
    let stage = Stage::open();
    let seen = stage.enter("Title");
    let hold = |millis| play(None, vec![beat("w", millis)]);
    let start = Instant::now();
    stage.act(&seen, hold(300)).expect("a held key");
    assert!(start.elapsed() >= Duration::from_millis(300));
    assert!(!is_down(VK_W.0), "it is up again");
    stage.expect_text(TITLE, "w");

    let seen = stage.look();
    let action = stage.allow(&seen, hold(8_000));
    let watch = stage.watch.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        let was_down = is_down(VK_W.0);
        watch.stop();
        (was_down, Instant::now())
    });
    let result = stage.sink.execute(action);
    let (was_down, stopped_at) = stopper.join().expect("no panic");
    assert!(was_down, "it was really held");
    assert!(result.is_err(), "it was stopped");
    let time = stopped_at.elapsed();
    assert!(!is_down(VK_W.0), "a stop lets go of the key");
    println!("let go {time:?} after the stop");
    assert!(time < Duration::from_millis(200));
}

#[test]
#[ignore = "clicks and types"]
fn plays_a_sequence_without_the_ai() {
    let stage = Stage::open();
    let seen = stage.enter("Title");
    let start = Instant::now();
    let beats = ["a", "a", "ab", "b", "", "c"].map(|keys| beat(keys, 40));
    stage
        .act(&seen, play(None, beats.to_vec()))
        .expect("a sequence");
    println!("6 beats of 40 ms took {:?}", start.elapsed());
    // "a" stays down from the second beat to the third, and "b" to the fourth.
    stage.expect_text(TITLE, "aabc");

    let seen = stage.look();
    let pointer = || {
        let mut at = POINT::default();
        // SAFETY: `at` is valid for writing.
        unsafe { GetCursorPos(&mut at) }.expect("a desktop");
        at
    };
    let before = pointer();
    let turn = Beat {
        turn: (60, 30),
        ..beat("", 100)
    };
    stage.act(&seen, play(None, vec![turn])).expect("a turn");
    let after = pointer();
    println!("turned from {before:?} to {after:?}");
    assert!(after.x > before.x && after.y > before.y);

    // A button needs a place, because the pointer is free.
    let press = Beat {
        button: Some(Button::Left),
        ..beat("", 40)
    };
    let blind = stage.act(&seen, play(None, vec![press.clone()]));
    assert_eq!(blind, nothing(Problem::PointerFree));
    let place = middle(&seen, "Save");
    stage
        .act(&seen, play(Some(place), vec![press; 2]))
        .expect("two clicks");
    assert_eq!(stage.log(), "Save;Save;");
    assert!(!is_down(VK_LBUTTON.0));
}

#[test]
#[ignore = "clicks and types"]
fn reacts_to_a_change_much_faster_than_an_ai() {
    let stage = Stage::open();
    let react = |seen: &UiSnapshot, when, once, millis| Action::React {
        area: find(seen, "Notes").bounds,
        when,
        reply: Play {
            at: None,
            beats: vec![beat("x", 20)],
        },
        time: Duration::from_millis(millis),
        once,
    };
    // Nothing changes there, so nothing is pressed.
    let seen = stage.enter("Title");
    let result = stage.act(&seen, react(&seen, Sight::Changes, false, 400));
    assert_eq!(result, Err(Problem::NeverCame.maybe_done()));
    assert_eq!(stage.text(TITLE), "");

    let seen = stage.look();
    let action = stage.allow(&seen, react(&seen, Sight::Changes, true, 5_000));
    let window = stage.window.handle().0 as usize;
    let changer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(400));
        let changed_at = Instant::now();
        let text = HSTRING::from("MMMMMMMMMMMMMMMMMMMMMMMMMMMMM\r\n".repeat(6));
        // SAFETY: Windows copies the text into the other process.
        unsafe {
            SendMessageTimeoutW(
                control(HWND(window as *mut _), NOTES),
                WM_SETTEXT,
                WPARAM(0),
                LPARAM(text.as_ptr() as isize),
                SMTO_NORMAL,
                3_000,
                None,
            )
        };
        changed_at
    });
    stage.sink.execute(action).expect("a reaction");
    let done_at = Instant::now();
    let time = done_at - changer.join().expect("no panic");
    println!("the key of 20 ms was up again {time:?} after the change");
    assert!(time < Duration::from_millis(400));
    stage.expect_text(TITLE, "x");

    // The colour is there all the time, so it presses again and again, until
    // the user stops it.
    let seen = stage.look();
    let white = Sight::Shows([255, 255, 255]);
    let action = stage.allow(&seen, react(&seen, white, false, 20_000));
    let watch = stage.watch.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        watch.stop();
        Instant::now()
    });
    assert!(stage.sink.execute(action).is_err(), "it was stopped");
    let stopped_at = stopper.join().expect("no panic");
    println!("ended {:?} after the stop", stopped_at.elapsed());
    assert!(stopped_at.elapsed() < Duration::from_millis(700));
    assert!(!is_down(VK_X.0));
    thread::sleep(Duration::from_millis(100));
    assert!(stage.text(TITLE).len() > 3, "{}", stage.text(TITLE));
}

#[test]
#[ignore = "clicks and types"]
fn a_window_that_moved_never_gets_a_wrong_click() {
    let stage = Stage::open();
    let window = stage.window.handle();
    // Moves by one row of buttons, so "Open" is now where "Save" was, and then
    // far away.
    for (dx, dy) in [(0, -30), (310, 95)] {
        let seen = stage.look();
        let mut now = RECT::default();
        // SAFETY: `now` is valid for writing, and the rest are plain values.
        unsafe {
            GetWindowRect(window, &mut now).expect("the window is open");
            let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(window, None, now.left + dx, now.top + dy, 0, 0, flags)
                .expect("the window moves");
        }
        stage
            .act(&seen, click(&seen, "Save", Click::Double))
            .expect("a click at the new place");
    }
    assert_eq!(stage.log(), "Save;Save;Save;Save;");
}

#[test]
#[ignore = "clicks and types"]
fn a_covered_target_is_not_clicked() {
    let stage = Stage::open();
    let seen = stage.look();
    let action = stage.allow(&seen, click(&seen, "Title", Click::Single));
    let cover = TestWindow::open();
    assert_eq!(stage.sink.execute(action), nothing(Problem::Covered));
    drop(cover);
}

#[test]
#[ignore = "clicks and types"]
fn a_target_that_changed_is_not_clicked() {
    let stage = Stage::open();
    let save = control(stage.window.handle(), SAVE);
    let seen = stage.look();
    let press = |kind| stage.act(&seen, click(&seen, "Save", kind));

    // SAFETY: plain calls with our own window.
    unsafe { SetWindowTextW(save, w!("Delete everything")) }.expect("a new name");
    assert_eq!(press(Click::Single), nothing(Problem::Changed));
    // SAFETY: as above.
    unsafe { SetWindowTextW(save, w!("Save")) }.expect("the old name");

    // SAFETY: as above.
    let _ = unsafe { EnableWindow(save, false) };
    assert_eq!(press(Click::Single), nothing(Problem::Disabled));
    assert_eq!(press(Click::Double), nothing(Problem::Disabled));

    stage.post(WM_DESTROY_CHILD, SAVE);
    assert_eq!(press(Click::Single), nothing(Problem::Gone));

    let old = stage.allow(&seen, click(&seen, "Open", Click::Single));
    stage.look();
    assert_eq!(stage.sink.execute(old), nothing(Problem::OldSnapshot));
    assert_eq!(stage.log(), "");
}

#[test]
#[ignore = "clicks and types"]
fn never_types_after_the_focus_moved() {
    let stage = Stage::open();
    let seen = stage.enter("Title");
    let to_notes = stage.allow(&seen, type_text("private"));
    let to_password = stage.allow(&seen, type_text("private"));
    stage.post(WM_FOCUS, NOTES);
    assert_eq!(stage.sink.execute(to_notes), nothing(Problem::FocusMoved));
    stage.post(WM_FOCUS, SECRET);
    assert_eq!(stage.sink.execute(to_password), nothing(Problem::Password));

    // The gate saw no focus, the user agreed, and then a password field got it.
    let mut unknown = stage.enter("Title");
    for element in &mut unknown.elements {
        element.state.focused = false;
    }
    let approved = stage.allow(&unknown, type_text("private"));
    stage.post(WM_FOCUS, SECRET);
    assert_eq!(stage.sink.execute(approved), nothing(Problem::Password));

    for id in [TITLE, NOTES, SECRET] {
        assert_eq!(stage.text(id), "");
    }
}

#[test]
#[ignore = "clicks and types"]
fn typing_ends_within_50_ms_of_a_key_press() {
    let mut stage = Stage::open();
    let long = "0123456789".repeat(1_000);
    let window = stage.window.handle().0 as isize;
    let mut delays = Vec::new();
    for _ in 0..20 {
        let seen = stage.enter("Title");
        let already = stage.text(TITLE).len();
        let user = thread::spawn(move || {
            while text(HWND(window as _), TITLE).len() < already + 20 {
                thread::sleep(Duration::from_millis(1));
            }
            let pressed = Instant::now();
            send_key(VK_ESCAPE, true, 0);
            send_key(VK_ESCAPE, false, 0);
            pressed
        });
        let result = stage.act(&seen, type_text(&long));
        let pressed = user.join().expect("the user");
        assert_eq!(
            result,
            Err(ActError {
                problem: Problem::NotLive(NotLive::Stopped),
                may_have_acted: true
            })
        );
        let last = stage.watch.injector().last_batch.lock().expect("no panic");
        delays.push(last.expect("typing").saturating_duration_since(pressed));
        drop(last);
        // The app may still have to catch up, but not for long.
        thread::sleep(Duration::from_millis(200));
        let typed = stage.text(TITLE);
        thread::sleep(Duration::from_millis(100));
        assert_eq!(stage.text(TITLE), typed, "nothing comes later");
        stage.begin_again();
    }
    delays.sort();
    println!(
        "typing ended after: median {:?}, worst {:?}",
        delays[10], delays[19]
    );
    assert!(delays[19] < Duration::from_millis(50));
}

#[test]
#[ignore = "clicks and types"]
fn does_nothing_while_the_user_holds_a_key() {
    let hold_shift = || assert!(send_key(VK_LSHIFT, true, 0));
    let stage = Stage::open_after(|| {
        hold_shift();
        thread::sleep(Duration::from_millis(50));
    });
    let seen = stage.look();
    let result = stage.act(&seen, click(&seen, "Title", Click::Single));
    assert_eq!(result, nothing(Problem::KeyHeld));
}

#[test]
#[ignore = "clicks and types"]
fn a_frozen_app_is_given_up_and_not_clicked_later() {
    let stage = Stage::open();
    let seen = stage.look();
    for kind in [Click::Single, Click::Double] {
        let seen = if kind == Click::Single {
            seen.clone()
        } else {
            stage.look()
        };
        let action = stage.allow(&seen, click(&seen, "Save", kind));
        stage.post(WM_FREEZE, 0);
        let start = Instant::now();
        let result = stage.sink.execute(action);
        println!(
            "frozen app, {kind:?}: {result:?} after {:?}",
            start.elapsed()
        );
        assert!(start.elapsed() < Duration::from_millis(600));
        assert_eq!(result, nothing(Problem::NoAnswer));
        thread::sleep(Duration::from_millis(2_200));
        assert_eq!(stage.log(), "");
    }
}

#[test]
#[ignore = "clicks and types"]
fn a_button_that_opens_a_dialog_does_not_block_the_agent() {
    let stage = Stage::open();
    let seen = stage.look();
    let start = Instant::now();
    let result = stage.act(&seen, click(&seen, "Open", Click::Single));
    println!("opening a dialog: {result:?} after {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_millis(600));
    thread::sleep(Duration::from_millis(200));
    find(&stage.look(), "OK");
}

#[test]
#[ignore = "clicks and types"]
fn a_click_that_does_nothing_is_never_a_success() {
    let stage = Stage::open();
    let text = PrivateText::new;
    let kinds = [Click::Single, Click::Double].into_iter().cycle();
    let expectations = [
        None,
        Some(Expected::WindowTitle(text("A dialog"))),
        Some(Expected::Appears(text("OK"))),
        // Already there before the click.
        Some(Expected::WindowTitle(text("acting test"))),
        Some(Expected::Appears(text("Save"))),
        Some(Expected::TargetGone),
        Some(Expected::TargetOn(true)),
        Some(Expected::TargetText(text("Idle"))),
        // Once more, now without the mouse.
        Some(Expected::WindowTitle(text("A dialog"))),
    ];
    for (expected, kind) in expectations.into_iter().zip(kinds) {
        let seen = stage.look();
        let action = click(&seen, "Idle", kind);
        let outcome = stage.check(&seen, action, expected.clone());
        assert_ne!(outcome, Outcome::Confirmed, "{expected:?}");
    }
    assert_ne!(stage.text(CLOCK), "clock", "the screen did change");
}

#[test]
#[ignore = "clicks and types"]
fn what_worked_is_confirmed_and_what_failed_is_not() {
    let stage = Stage::open();
    let text = PrivateText::new;

    // A box that goes on, and then off although we want it on.
    let on = Some(Expected::TargetOn(true));
    let mut seen = stage.look();
    assert_eq!(find(&seen, "Remember").state.on, Some(false));
    let press =
        |seen: &UiSnapshot| stage.check(seen, click(seen, "Remember", Click::Single), on.clone());
    assert_eq!(press(&seen), Outcome::Confirmed);
    seen = stage.look();
    assert_eq!(find(&seen, "Remember").state.on, Some(true));
    assert_eq!(press(&seen), Outcome::Contradicted);

    let seen = stage.look();
    let id = find(&seen, "Title").id;
    let set = Action::SetText {
        id,
        text: text("été"),
    };
    assert_eq!(stage.check(&seen, set, None), Outcome::Confirmed);

    let seen = stage.look();
    let focus = click(&seen, "Notes", Click::Single);
    let focused = Some(Expected::TargetFocused);
    let first = stage.check(&seen, focus, focused.clone());
    assert_eq!(first, Outcome::Confirmed);
    let seen = stage.look();
    let again = stage.check(&seen, click(&seen, "Notes", Click::Single), focused);
    assert_eq!(again, Outcome::NotConfirmed, "it had the focus already");
    let seen = stage.look();
    assert_eq!(stage.check(&seen, type_text("à"), None), Outcome::Confirmed);

    // The field makes capitals of it.
    let seen = stage.enter("Code");
    let typed = stage.check(&seen, type_text("abc"), None);
    assert_eq!(typed, Outcome::Contradicted);
    assert_eq!(stage.text(CODE), "ABC");

    let seen = stage.look();
    let dialog = Some(Expected::WindowTitle(text("a dialog")));
    let start = Instant::now();
    let opened = stage.check(&seen, click(&seen, "Open", Click::Single), dialog);
    println!("a dialog was confirmed after {:?}", start.elapsed());
    assert_eq!(opened, Outcome::Confirmed);

    let seen = stage.look();
    let gone = Some(Expected::TargetGone);
    let closed = stage.check(&seen, click(&seen, "OK", Click::Single), gone);
    assert_eq!(closed, Outcome::Confirmed);
}

/// Needs you: open a window as administrator, keep it in front, and set
/// SKYMITT_ADMIN_TEST=1. Presses nothing.
#[test]
#[ignore = "needs an administrator window in front"]
fn nothing_starts_behind_an_administrator_window() {
    if std::env::var("SKYMITT_ADMIN_TEST").is_err() {
        println!("skipped: SKYMITT_ADMIN_TEST is not set");
        return;
    }
    let watch = InputWatch::start().expect("the watch starts");
    println!("put the administrator window in front now");
    thread::sleep(Duration::from_secs(8));
    assert_eq!(watch.verify_hook(), Err(HookDead));
}
