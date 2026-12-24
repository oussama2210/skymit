//! Tests that show the agent's cursor on the real screen for a few seconds.
//! They press no keys and do not move the mouse:
//!
//! `cargo test -p skymitt-platform-win -- --ignored --test-threads=1 --nocapture overlay_tests`

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::*;
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetForegroundWindow, GetWindowRect, IsWindowVisible, PostMessageW,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WindowFromPoint,
};
use windows::core::w;

use crate::{Declined, InputWatch, Look, Mood, Overlay};

const PAUSE: Duration = Duration::from_millis(500);

fn windows() -> Vec<HWND> {
    let mut found = Vec::new();
    let mut last = None;
    // SAFETY: takes a constant name and returns handles that we only compare.
    while let Ok(window) = unsafe { FindWindowExW(None, last, w!("SkymittOverlay"), None) } {
        found.push(window);
        last = Some(window);
    }
    found
}

fn window_at(x: i32, y: i32) -> HWND {
    // SAFETY: takes plain values.
    unsafe { WindowFromPoint(POINT { x, y }) }
}

fn is_ours(x: i32, y: i32) -> bool {
    windows().contains(&window_at(x, y))
}

/// Red, green and blue of one pixel in a screenshot.
fn pixel(x: i32, y: i32) -> [u8; 3] {
    // SAFETY: the screen's own picture, released after one read.
    let colour = unsafe {
        let dc = GetDC(None);
        let colour = GetPixel(dc, x, y);
        ReleaseDC(None, dc);
        colour
    };
    let [red, green, blue, _] = colour.0.to_le_bytes();
    [red, green, blue]
}

/// The middle of the display, and a place inside the cloud.
fn places() -> ((i32, i32), (i32, i32)) {
    let display = Overlay::main_display();
    let middle = display.left + display.width as i32 / 2;
    let half = display.top + display.height as i32 / 2;
    ((middle, half), (middle + 25, display.top + 50))
}

/// The only one of our windows that clicks do not go through.
fn stop_button() -> HWND {
    windows()
        .into_iter()
        .find(|window| {
            let mut area = RECT::default();
            // SAFETY: `area` is valid for writing.
            let is_shown = unsafe {
                let _ = GetWindowRect(*window, &mut area);
                IsWindowVisible(*window).as_bool()
            };
            let (x, y) = (
                i32::midpoint(area.left, area.right),
                i32::midpoint(area.top, area.bottom),
            );
            is_shown && window_at(x, y) == *window
        })
        .expect("a stop button")
}

fn processor_time() -> Duration {
    let mut times = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut times;
    // SAFETY: all four are valid for writing.
    unsafe { GetProcessTimes(GetCurrentProcess(), made, ended, kernel, user) }.expect("times");
    let ticks = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

#[test]
#[ignore = "shows the cursor on the screen"]
fn clicks_go_through_everything_but_the_stop_button() {
    // SAFETY: takes nothing and returns a handle that we only compare.
    let focus = || unsafe { GetForegroundWindow() };
    let before = focus();
    let presses = Arc::new(AtomicU32::new(0));
    let count = presses.clone();
    let overlay = Overlay::start_visible_to_capture(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let ((x, y), (cloud_x, cloud_y)) = places();
    overlay.show(Mood::Working, "Testing the cursor");
    overlay.move_to(x, y);
    thread::sleep(PAUSE);

    let [red, _, blue] = pixel(cloud_x, cloud_y);
    assert!(blue > 180 && blue > red, "the cloud is not on the screen");
    assert!(!is_ours(x + 5, y + 6), "the pointer catches clicks");
    assert!(!is_ours(cloud_x, cloud_y), "the cloud catches clicks");
    assert_eq!(focus(), before, "the overlay took the focus");

    // A message to our own window. The mouse does not move.
    let button = stop_button();
    // SAFETY: our own window.
    unsafe { PostMessageW(Some(button), WM_LBUTTONDOWN, WPARAM(0), LPARAM(0)) }.expect("a message");
    thread::sleep(PAUSE);
    assert_eq!(presses.load(Ordering::SeqCst), 1);
    assert_eq!(focus(), before, "the stop button took the focus");

    overlay.show(Mood::Ready, "Ready");
    thread::sleep(PAUSE);
    // SAFETY: our own window.
    assert!(!unsafe { IsWindowVisible(button) }.as_bool());
    drop(overlay);
    assert!(windows().is_empty(), "a window was left behind");
    assert_eq!(presses.load(Ordering::SeqCst), 1, "closing is not a stop");
}

#[test]
#[ignore = "shows the cursor on the screen"]
fn the_dock_makes_room_for_a_click() {
    let overlay = Overlay::start_visible_to_capture(|| {});
    let ((x, _), _) = places();
    let top = Overlay::main_display().top;
    overlay.show(Mood::Working, "Opening a tab");
    thread::sleep(PAUSE);
    let mut area = RECT::default();
    // SAFETY: `area` is valid for writing.
    unsafe { GetWindowRect(stop_button(), &mut area) }.expect("a place");
    let (old_x, old_y) = (
        i32::midpoint(area.left, area.right),
        i32::midpoint(area.top, area.bottom),
    );
    assert!(is_ours(old_x, old_y) && old_x > x && old_y > top);
    overlay.move_to(old_x, old_y);
    thread::sleep(PAUSE);
    assert!(!is_ours(old_x, old_y), "our button covers the target");
}

#[test]
#[ignore = "shows the cursor on the screen"]
fn it_is_left_out_of_screenshots() {
    let (_, (x, y)) = places();
    let shows_cloud = |overlay: &Overlay| {
        overlay.show(Mood::Waiting, "Testing screenshots");
        thread::sleep(PAUSE);
        // The edge of the cloud grows and shrinks, but its inside stays blue.
        let [red, _, blue] = pixel(x, y);
        blue > 180 && blue > red.saturating_add(40)
    };
    let empty = pixel(x, y);
    assert!(
        empty[2] <= 180 || empty[2] <= empty[0].saturating_add(40),
        "a blue background"
    );
    assert!(shows_cloud(&Overlay::start_visible_to_capture(|| {})));
    let hidden = Overlay::start(Look::default(), || {}).expect("an overlay");
    assert!(!shows_cloud(&hidden), "a screenshot shows the cloud");
    // The pointer, the cloud, its label, the stop button and the marks.
    assert_eq!(windows().len(), 5, "but it was there");
}

#[test]
#[ignore = "shows the cursor on the screen"]
fn it_is_light() {
    let overlay = Overlay::start(Look::default(), || {}).expect("an overlay");
    let display = Overlay::main_display();
    let measure = |name: &str, act: &dyn Fn()| {
        thread::sleep(PAUSE);
        let (start, before) = (Instant::now(), processor_time());
        act();
        let share = (processor_time() - before).as_secs_f64() / start.elapsed().as_secs_f64();
        println!("{name}: {:.1}% of one processor core", share * 100.0);
        share
    };
    let idle = measure("idle", &|| thread::sleep(Duration::from_secs(3)));
    overlay.show(Mood::Working, "Working");
    // Each picture of the cloud is drawn once and then used again.
    let first = measure("working, the first time", &|| {
        thread::sleep(Duration::from_secs(6));
    });
    let calm = measure("working, after that", &|| {
        thread::sleep(Duration::from_secs(6));
    });
    let busy = measure("moving without a break", &|| {
        for i in 0..20 {
            let x = display.width as i32 * (1 + i % 2 * 8) / 10;
            let y = display.height as i32 * (3 + i % 5) / 10;
            let asked = Instant::now();
            overlay.move_to(display.left + x, display.top + y);
            overlay.show_click();
            assert!(
                asked.elapsed() < Duration::from_millis(20),
                "it made us wait"
            );
            thread::sleep(Duration::from_millis(250));
        }
    });
    assert!(idle < 0.01, "it works while nothing happens");
    assert!(first < 0.3 && calm < 0.05 && busy < 0.6, "too heavy");
}

struct AlwaysAsk;

impl RiskClassifier for AlwaysAsk {
    fn classify(&self, _: &Action, _: Option<&Element>, _: Option<&WindowInfo>) -> Assessment {
        Assessment::new(Risk::Confirm, "a test")
    }
}

fn pending(gate: &Gate, now: Instant) -> PendingApproval {
    let snapshot = UiSnapshot {
        id: SnapshotId(1),
        taken_at: now,
        window: WindowInfo {
            app: AppId::new("test.exe"),
            title: PrivateText::new("A test"),
            integrity: Integrity::Normal,
        },
        elements: Vec::new(),
        truncated: false,
    };
    let proposal = Proposal {
        snapshot: snapshot.id,
        action: Action::Press(KeyCombo {
            modifiers: Modifiers::default(),
            key: Key::Tab,
        }),
    };
    match gate.review(proposal, &snapshot, ResponseState::Complete, now) {
        Verdict::NeedsApproval(pending) => pending,
        other => panic!("expected a question, got {other:?}"),
    }
}

/// The box, if it is on the screen.
fn question_box() -> Option<HWND> {
    // SAFETY: takes a constant name. The handle is only asked whether it shows.
    unsafe {
        let window = FindWindowExW(None, None, w!("SkymittBox"), None).ok()?;
        IsWindowVisible(window).as_bool().then_some(window)
    }
}

/// Sends a click to our own box as a program would. The mouse does not move.
/// `across` is a part of the width, and `up` the distance from the bottom.
fn click_like_a_program(across: f32, up: i32) {
    let window = question_box().expect("the box");
    let mut area = RECT::default();
    // SAFETY: `area` is valid for writing, and the window is ours.
    unsafe {
        GetWindowRect(window, &mut area).expect("a place");
        let x = ((area.right - area.left) as f32 * across) as isize;
        let y = if up < 0 {
            -up
        } else {
            area.bottom - area.top - up
        } as isize;
        for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            PostMessageW(Some(window), message, WPARAM(0), LPARAM(y << 16 | x)).expect("a message");
        }
    }
}

/// Asks a question and does something while it is open.
fn while_asked(now: Instant, act: impl FnOnce(&InputWatch) + Send) -> (Declined, Duration, bool) {
    let watch = Arc::new(InputWatch::start().expect("the hook"));
    let stopper = watch.clone();
    let overlay = Overlay::start(Look::default(), move || stopper.stop()).expect("an overlay");
    let run = watch.begin_run().expect("idle");
    let gate = Gate::new(run, vec![AppId::new("test.exe")], AlwaysAsk);
    let words = Prompt {
        question: "This is a test. You do not have to answer.",
        details: vec![Detail {
            name: "Press",
            value: PrivateText::new("Tab"),
        }],
        yes: "Yes",
        no: "No",
        more: "More",
        hint: "It closes by itself.",
    };
    let pending = pending(&gate, now);
    thread::scope(|scope| {
        let helper = scope.spawn(|| {
            // Until a yes would count.
            thread::sleep(Duration::from_millis(1200));
            assert!(watch.is_paused(), "the executor must not act now");
            act(&watch);
            Instant::now()
        });
        let declined = overlay.ask(&watch, pending, words).expect_err("not a yes");
        let end = Instant::now();
        assert!(question_box().is_none(), "the box is still there");
        assert!(!watch.is_paused());
        let acted = helper.join().expect("the helper");
        (
            declined,
            end.saturating_duration_since(acted),
            gate.run().is_live(),
        )
    })
}

const YES: (f32, i32) = (0.72, 72);
const NO: (f32, i32) = (0.28, 72);
const STOP: (f32, i32) = (0.9, -40);

#[test]
#[ignore = "shows the question on the screen"]
fn a_program_cannot_say_yes_but_no_works() {
    // SAFETY: takes nothing and returns a handle that we only compare.
    let focus = || unsafe { GetForegroundWindow() };
    let before = focus().0 as isize;
    let (declined, _, is_live) = while_asked(Instant::now(), |_| {
        assert_eq!(focus().0 as isize, before, "the box took the focus");
        click_like_a_program(YES.0, YES.1);
        thread::sleep(PAUSE);
        assert!(question_box().is_some(), "a program answered yes");
        click_like_a_program(NO.0, NO.1);
    });
    assert_eq!(declined, Declined::No);
    assert!(is_live, "a no refuses one action and not the task");
}

#[test]
#[ignore = "shows the question on the screen"]
fn stopping_ends_the_question_at_once() {
    let (declined, time, is_live) = while_asked(Instant::now(), InputWatch::stop);
    println!("the box went away after {} ms", time.as_millis());
    assert_eq!((declined, is_live), (Declined::Stopped, false));
    let (declined, _, is_live) = while_asked(Instant::now(), |_| {
        click_like_a_program(STOP.0, STOP.1);
    });
    assert_eq!((declined, is_live), (Declined::Stopped, false));
}

#[test]
#[ignore = "shows the question on the screen"]
fn no_answer_means_no() {
    // Two seconds are left.
    let start = Instant::now().checked_sub(APPROVAL_WINDOW - Duration::from_secs(2));
    let (declined, _, is_live) = while_asked(start.expect("a long uptime"), |_| {});
    assert_eq!((declined, is_live), (Declined::NoAnswer, true));
}
