//! Tests that read a real window. They open a small window of our own in a
//! second process, because the reader never reads its own program. Nothing is
//! clicked or typed. Ignored by default, because they need a desktop.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{AppId, Apps, Integrity, Role, Scope, UiSnapshot, UiTree};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BS_AUTOCHECKBOX, CreatePopupMenu, CreateWindowExW, DispatchMessageW, ES_PASSWORD,
    ES_READONLY, FindWindowExW, GetMessageW, MF_STRING, MSG, PM_REMOVE, PeekMessageW, SW_HIDE,
    SW_SHOWNOACTIVATE, ShowWindow, TPM_LEFTALIGN, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW, WS_POPUP,
    WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

use crate::{ReadError, UiReader};

pub(crate) const MODE: &str = "SKYMITT_TEST_WINDOW";
pub(crate) const READY: &str = "the window is ready";

/// The second process. Closes with the test, also when it fails.
pub(crate) struct Window {
    process: Child,
    handle: isize,
}

impl Window {
    fn open(mode: &str) -> Self {
        Self::open_test("reader_tests::the_window_in_the_second_process", mode)
    }

    /// `test` opens the window, then prints `READY` and the window handle.
    pub(crate) fn open_test(test: &str, mode: &str) -> Self {
        let mut child = Command::new(std::env::current_exe().expect("a path"))
            .args(["--ignored", "--exact", "--nocapture"])
            .arg(test)
            .env(MODE, mode)
            .stdout(Stdio::piped())
            .spawn()
            .expect("a second process");
        let output = child.stdout.take().expect("its output");
        // Made first, so that the process also ends if this fails.
        let mut window = Self {
            process: child,
            handle: 0,
        };
        window.handle = BufReader::new(output)
            .lines()
            .map_while(Result::ok)
            .find_map(|line| line.split_once(READY)?.1.trim().parse().ok())
            .expect("the window did not open");
        window
    }

    pub(crate) fn handle(&self) -> HWND {
        HWND(self.handle as _)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

pub(crate) fn own_app() -> AppId {
    let path = std::env::current_exe().expect("a path");
    AppId::new(&path.file_name().expect("a name").to_string_lossy())
}

fn read(reader: &UiReader) -> Result<UiSnapshot, ReadError> {
    reader.snapshot(Scope::App(own_app()), &Apps::Only(vec![own_app()]))
}

/// Not a test. Does nothing unless a test below starts it as a second process.
#[test]
#[ignore = "only used by the other tests"]
fn the_window_in_the_second_process() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let add = |parent, class: PCWSTR, name: PCWSTR, style: i32, y| {
        // SAFETY: the strings are static and the parent is our own window.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                name,
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style as u32),
                10,
                y,
                200,
                25,
                Some(parent),
                None,
                None,
                None,
            )
        }
        .expect("a control")
    };
    // SAFETY: plain calls with our own windows, on the thread that made them.
    unsafe {
        let module = GetModuleHandleW(None).expect("our own module").into();
        // The class "#32770" is an ordinary dialog and needs no registration.
        let main: HWND = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("#32770"),
            w!("skymitt reading test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            120,
            120,
            420,
            260,
            None,
            None,
            Some(module),
            None,
        )
        .expect("a window");
        add(main, w!("BUTTON"), w!("Supprimer l'élément"), 0, 10);
        let off = add(main, w!("BUTTON"), w!("Not now"), 0, 40);
        let _ = EnableWindow(off, false);
        add(main, w!("BUTTON"), w!("Remember"), BS_AUTOCHECKBOX, 70);
        add(main, w!("EDIT"), w!("hello"), 0, 100);
        add(main, w!("EDIT"), w!("fixed"), ES_READONLY, 160);
        let secret = add(main, w!("EDIT"), w!("TOP-SECRET"), ES_PASSWORD, 130);
        let _ = SetFocus(Some(secret));

        let mut message = MSG::default();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(200) {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            thread::sleep(Duration::from_millis(5));
        }
        println!("{READY} {}", main.0 as isize);
        if mode == "tooltip" {
            // Lies above its owner, and belongs to the same program.
            let tooltip = CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Saves the file"),
                WS_POPUP,
                150,
                200,
                96,
                25,
                Some(main),
                None,
                None,
                None,
            )
            .expect("a tooltip");
            // Never the active window, like a real one.
            let _ = ShowWindow(tooltip, SW_SHOWNOACTIVATE);
        }
        if mode == "menu" {
            let menu = CreatePopupMenu().expect("a menu");
            AppendMenuW(menu, MF_STRING, 1, w!("Delete file")).expect("an item");
            let _ = TrackPopupMenu(menu, TPM_LEFTALIGN, 300, 300, None, main, None);
        }
        if mode == "frozen" {
            thread::sleep(Duration::from_secs(60));
        }
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

#[test]
#[ignore = "opens a window"]
fn reads_the_controls_of_a_window() {
    let _window = Window::open("normal");
    let snapshot = read(&UiReader::start()).expect("a readable window");
    assert_eq!(snapshot.window.app, own_app());
    assert_eq!(snapshot.window.title.expose(), "skymitt reading test");
    assert_eq!(snapshot.window.integrity, Integrity::Normal);
    assert!(!snapshot.truncated);

    let find = |role, name: &str| {
        snapshot
            .elements
            .iter()
            .find(|e| e.role == role && e.name.expose() == name)
            .unwrap_or_else(|| panic!("no {role:?} {name:?}"))
    };
    let button = find(Role::Button, "Supprimer l'élément");
    assert!(button.state.enabled && !button.state.is_password);
    assert!(button.bounds.width >= 200 && button.bounds.left > 120);
    assert!(!find(Role::Button, "Not now").state.enabled);
    find(Role::CheckBox, "Remember");

    let passwords: Vec<_> = snapshot
        .elements
        .iter()
        .filter(|e| e.state.is_password)
        .collect();
    let edits = snapshot.elements.iter().filter(|e| e.role == Role::Edit);
    assert_eq!(edits.count(), 2, "a read-only field is not a text field");
    assert_eq!(passwords.len(), 1);
    assert_eq!(passwords[0].role, Role::Edit);
    let focused: Vec<_> = snapshot
        .elements
        .iter()
        .filter(|e| e.state.focused)
        .collect();
    assert!(focused.len() <= 1 && focused.iter().all(|e| e.state.is_password));
    let all_names: String = snapshot.elements.iter().map(|e| e.name.expose()).collect();
    assert!(!all_names.contains("TOP-SECRET"), "never read a password");
}

/// Apps often hide a control and keep it, and then it still answers.
#[test]
#[ignore = "opens a window"]
fn a_hidden_control_is_gone_for_the_user() {
    let window = Window::open("normal");
    let reader = UiReader::start();
    let snapshot = read(&reader).expect("a readable window");
    let place = snapshot
        .elements
        .iter()
        .position(|e| e.name.expose() == "Remember")
        .expect("the box");
    let is_hidden = || {
        reader
            .ask(move |session, _| {
                let latest = session.latest.as_ref().expect("a snapshot");
                session.uia.is_hidden(&latest.live[place])
            })
            .expect("an answer")
    };
    assert!(!is_hidden());
    // SAFETY: plain calls with the window of the second process.
    unsafe {
        let remember = FindWindowExW(Some(window.handle()), None, None, w!("Remember"));
        let _ = ShowWindow(remember.expect("the box"), SW_HIDE);
    }
    assert!(is_hidden());
}

/// A menu is a window of its own.
#[test]
#[ignore = "opens a window"]
fn an_open_menu_is_part_of_the_window() {
    let _window = Window::open("menu");
    thread::sleep(Duration::from_millis(500));
    let snapshot = read(&UiReader::start()).expect("a readable window");
    let has = |role, name: &str| {
        snapshot
            .elements
            .iter()
            .any(|e| e.role == role && e.name.expose() == name)
    };
    assert!(has(Role::MenuItem, "Delete file"));
    assert!(has(Role::Button, "Not now"));
}

/// Chrome shows its tooltips this way. They hid the whole window from us.
#[test]
#[ignore = "opens a window"]
fn a_tooltip_is_not_taken_for_the_window() {
    let _window = Window::open("tooltip");
    thread::sleep(Duration::from_millis(300));
    let snapshot = read(&UiReader::start()).expect("a readable window");
    assert_eq!(snapshot.window.title.expose(), "skymitt reading test");
    let count = |name: &str| {
        let named = snapshot.elements.iter().filter(|e| e.name.expose() == name);
        named.count()
    };
    assert_eq!(count("Not now"), 1);
    // It is also inside its owner, but must not be read twice.
    assert_eq!(count("Saves the file"), 1);
}

#[test]
#[ignore = "opens a window"]
fn an_app_that_is_not_listed_is_not_read() {
    let _window = Window::open("normal");
    let reader = UiReader::start();
    let other = Apps::Only(vec![AppId::new("notepad.exe")]);
    for scope in [Scope::Active, Scope::App(own_app())] {
        let result = reader.snapshot(scope, &other);
        assert!(
            matches!(result, Err(ReadError::NotAllowed | ReadError::NoWindow)),
            "{:?}",
            result.err()
        );
    }
    let missing = Scope::App(AppId::new("no-such-app.exe"));
    let allowed = Apps::Only(vec![AppId::new("no-such-app.exe")]);
    let result = reader.snapshot(missing, &allowed);
    assert_eq!(result.err(), Some(ReadError::NoWindow));
}

/// A frozen app must never hold the agent longer than 500 ms, and must not
/// spoil the next read of a healthy app.
#[test]
#[ignore = "opens a window"]
fn a_frozen_app_cannot_block_the_agent() {
    let reader = UiReader::start();
    let frozen = Window::open("frozen");
    // Windows itself notices a frozen app after 5 seconds. Cover both phases.
    let start = Instant::now();
    let mut worst = Duration::ZERO;
    let mut results = Vec::new();
    while start.elapsed() < Duration::from_secs(7) {
        let before = Instant::now();
        let result = read(&reader);
        worst = worst.max(before.elapsed());
        results.push(result.err());
        thread::sleep(Duration::from_millis(50));
    }
    println!(
        "frozen app: {} reads, worst wait {worst:?}, first {:?}, last {:?}",
        results.len(),
        results.first(),
        results.last()
    );
    assert!(worst < Duration::from_millis(550), "{worst:?}");
    assert!(results.iter().all(Option::is_some), "nothing was readable");
    assert_eq!(results.last(), Some(&Some(ReadError::NotResponding)));

    drop(frozen);
    let _healthy = Window::open("normal");
    let before = Instant::now();
    read(&reader).expect("a healthy window is readable at once");
    println!("next healthy app: {:?}", before.elapsed());
}
