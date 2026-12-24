//! Shows the agent's cloud and pointer above all windows.
//!
//! There are five small windows of our own, and a large one for marks. Clicks go through all of them,
//! except on the stop button and on the box that opens for a message or a
//! question. None of them can get the keyboard focus, and Windows leaves them
//! out of screenshots.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use skymitt_core::{ConfirmedBy, Mark, PrivateText, ScreenPoint, ScreenRect};
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMO_HARDWARE, INPUT_MESSAGE_SOURCE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_TOPMOST, IDC_ARROW,
    IDC_HAND, LoadCursorW, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW, SPI_GETCLIENTAREAANIMATION, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SetCursor, SetWindowDisplayAffinity, SetWindowPos, ShowWindow, SystemParametersInfoW,
    ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WINDOW_EX_STYLE, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSW, WNDPROC, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, w};

use crate::answer::{Heard, Presses, Spot};
use crate::approval::{Declined, Question};
use crate::hidden::HiddenMouse;
use crate::motion::{Flight, Point};
use crate::paint::{
    BUTTON_AREA, CLOUD_LOOP, Canvas, CardPlan, CardView, Colour, DockPlan, ICON, Mood, Painter,
    PointerView, cloud_size,
};
use crate::watch::{InputWatch, Owner};

/// The light in the cloud moves slowly, so few pictures are enough.
const CLOUD_PAUSE: Duration = Duration::from_millis(100);
const CLOUD_PICTURES: i32 = 60;
const PUFF: Duration = Duration::from_millis(340);
const PRESS: Duration = Duration::from_millis(80);

/// How long one move of the pointer takes. The agent never waits for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Speed {
    Calm,
    #[default]
    Balanced,
    Fast,
}

impl Speed {
    /// `distance` is in pixels of a display without scaling.
    fn time(self, distance: f32) -> Duration {
        let usual = (0.16 + distance / 6500.0).min(0.34);
        let factor = match self {
            Self::Calm => 1.4,
            Self::Balanced => 1.0,
            Self::Fast => 0.55,
        };
        Duration::from_secs_f32(usual * factor)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub colour: Colour,
    pub speed: Speed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the agent's cursor could not be shown")]
pub struct OverlayError;

/// The agent's cloud and pointer. They go away when this is dropped.
///
/// No call waits for a picture, so the cursor never slows the agent down.
#[derive(Debug)]
pub struct Overlay {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    questions: Arc<AtomicU32>,
}

impl Overlay {
    /// `stop` runs when the user clicks the stop button. It also runs if the
    /// cursor can no longer be shown, because the agent must never work without
    /// a visible sign. It must return quickly.
    pub fn start(
        look: Look,
        stop: impl Fn() + Send + 'static,
    ) -> std::result::Result<Self, OverlayError> {
        Self::open(look, true, stop, None)
    }

    /// The same, and a click on the cloud runs `talk`. Only a click by a person
    /// counts, because it opens the microphone. It must return quickly.
    pub fn start_with_talk(
        look: Look,
        stop: impl Fn() + Send + 'static,
        talk: impl Fn() + Send + 'static,
    ) -> std::result::Result<Self, OverlayError> {
        Self::open(look, true, stop, Some(Box::new(talk)))
    }

    fn open(
        look: Look,
        is_hidden_from_capture: bool,
        stop: impl Fn() + Send + 'static,
        talk: Option<Box<dyn Fn() + Send>>,
    ) -> std::result::Result<Self, OverlayError> {
        let shared = Arc::new(Shared::new().map_err(|_| OverlayError)?);
        let (ready, started) = mpsc::channel();
        let theirs = shared.clone();
        let thread = thread::Builder::new()
            .name("overlay".into())
            .spawn(move || {
                ON_STOP.set(Some(Box::new(stop)));
                let _guard = StopOnPanic;
                let cloud = if talk.is_some() {
                    Clicks::Talk
                } else {
                    Clicks::GoThrough
                };
                ON_TALK.set(talk.map(|talk| talk as Box<dyn Fn()>));
                let result =
                    Scene::open(look, is_hidden_from_capture, cloud).and_then(|mut scene| {
                        let _ = ready.send(true);
                        scene.run(&theirs)
                    });
                if result.is_err() {
                    press_stop();
                }
            })
            .map_err(|_| OverlayError)?;
        let overlay = Self {
            shared,
            thread: Some(thread),
            questions: Arc::default(),
        };
        match started.recv() {
            Ok(true) => Ok(overlay),
            _ => Err(OverlayError),
        }
    }

    /// Changes the picture in the cloud and the words below it. With
    /// [`Mood::Speaking`], the words open in a box and the pointer goes away.
    pub fn show(&self, mood: Mood, label: &str) {
        self.tell(|wanted| {
            wanted.mood = mood;
            wanted.label = PrivateText::new(label);
        });
    }

    /// Sends the pointer to a place, in physical pixels. A new place replaces
    /// the last one, even if the pointer is still on its way.
    ///
    /// The dock moves aside if the stop button would cover this place. That
    /// takes a moment, and until then a click there is refused as covered.
    pub fn move_to(&self, x: i32, y: i32) {
        self.tell(|wanted| wanted.target = Some((x, y)));
    }

    /// Shows a click where the pointer is going. Clicks nothing by itself.
    pub fn show_click(&self) {
        self.tell(|wanted| wanted.clicks += 1);
    }

    /// While a task of `watch` runs and the agent's pointer is there, the user's
    /// own pointer is hidden. It is back at once when the task ends, when there is
    /// a question, and when the user moves the mouse.
    pub fn hide_mouse(&self, watch: &InputWatch) {
        self.tell(|wanted| wanted.owner = Some(watch.owner()));
    }

    /// Draws these on the screen instead of the last ones. They stay where they
    /// are until the next call, also if the page below moves.
    pub fn mark(&self, marks: Vec<Mark>) {
        self.tell(|wanted| wanted.marks = Arc::new(marks));
    }

    /// Goes up when a question to the user opens and when it is gone, so it is odd
    /// in between. What the user says then is an answer, and no order.
    pub fn questions(&self) -> Arc<AtomicU32> {
        self.questions.clone()
    }

    pub(crate) fn open_question(&self, question: Question) {
        self.questions.fetch_add(1, Ordering::SeqCst);
        self.tell(|wanted| wanted.question = Some(Arc::new(question)));
    }

    pub(crate) fn close_question(&self) {
        self.tell(|wanted| wanted.question = None);
        self.questions.fetch_add(1, Ordering::SeqCst);
    }

    /// The user pressed the keys for yes. They do the same as the button.
    pub(crate) fn press_yes(&self) {
        self.tell(|wanted| wanted.yes_keys += 1);
    }

    /// The main display, in physical pixels.
    pub fn main_display() -> ScreenRect {
        let _aware = DpiAware::new();
        Display::main().area
    }

    fn tell(&self, change: impl FnOnce(&mut Wanted)) {
        change(&mut self.shared.wanted());
        self.shared.wake();
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.tell(|wanted| wanted.is_over = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What should be on the screen. Only the newest wish counts.
#[derive(Debug, Clone)]
struct Wanted {
    mood: Mood,
    /// May name something private, so it is never logged.
    label: PrivateText,
    target: Option<(i32, i32)>,
    clicks: u64,
    marks: Arc<Vec<Mark>>,
    question: Option<Arc<Question>>,
    yes_keys: u64,
    /// Whose mouse it is, for hiding the user's own pointer.
    owner: Option<Owner>,
    is_over: bool,
}

impl Wanted {
    /// Whether both show the same picture and words.
    fn says_the_same(&self, other: &Self) -> bool {
        let questions = (&self.question, &other.question);
        self.mood == other.mood
            && self.label == other.label
            && match questions {
                (Some(one), Some(two)) => Arc::ptr_eq(one, two),
                (one, two) => one.is_none() && two.is_none(),
            }
    }
}

#[derive(Debug)]
struct Shared {
    wanted: Mutex<Wanted>,
    changed: HANDLE,
}

// SAFETY: an event handle may be used from every thread.
unsafe impl Send for Shared {}
// SAFETY: as above, and the rest is behind a lock.
unsafe impl Sync for Shared {}

impl Shared {
    fn new() -> Result<Self> {
        Ok(Self {
            wanted: Mutex::new(Wanted {
                mood: Mood::Ready,
                label: PrivateText::new("Ready"),
                target: None,
                clicks: 0,
                marks: Arc::default(),
                question: None,
                yes_keys: 0,
                owner: None,
                is_over: false,
            }),
            // SAFETY: takes plain values. We own the handle. It resets itself.
            changed: unsafe { CreateEventW(None, false, false, None) }?,
        })
    }

    fn wanted(&self) -> MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        // SAFETY: the handle lives as long as `self`.
        let _ = unsafe { SetEvent(self.changed) };
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: we opened the handle and close it once.
        let _ = unsafe { CloseHandle(self.changed) };
    }
}

/// Makes this thread see real pixels, and undoes that at the end.
pub(crate) struct DpiAware(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT);

impl DpiAware {
    pub(crate) fn new() -> Self {
        // SAFETY: only concerns the current thread.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for DpiAware {
    fn drop(&mut self) {
        // SAFETY: the value came from the same call.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Display {
    area: ScreenRect,
    scale: f32,
}

impl Display {
    fn main() -> Self {
        // SAFETY: takes plain values.
        Self::describe(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
    }

    fn at(x: i32, y: i32) -> Self {
        // SAFETY: takes plain values.
        Self::describe(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
    }

    fn describe(monitor: HMONITOR) -> Self {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut same) = (96, 96);
        // SAFETY: all pointers are valid for writing, and the size is set.
        unsafe {
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        }
        let RECT {
            left,
            top,
            right,
            bottom,
        } = info.rcMonitor;
        Self {
            area: ScreenRect {
                left,
                top,
                width: (right - left).max(0) as u32,
                height: (bottom - top).max(0) as u32,
            },
            scale: dpi as f32 / 96.0,
        }
    }
}

/// Where the dock goes: the middle of the top, or beside it if the agent wants
/// to click there. The stop button would be in the way of that click.
fn dock_left(area: ScreenRect, width: i32, height: i32, target: Option<(i32, i32)>) -> i32 {
    const SPACE: i32 = 24;
    let middle = area.left + (area.width as i32 - width) / 2;
    let is_in_the_way = target.is_some_and(|(x, y)| {
        (middle - SPACE..middle + width + SPACE).contains(&x) && y < area.top + height + SPACE
    });
    if is_in_the_way {
        (middle + width + 2 * SPACE).min(area.left + area.width as i32 - width)
    } else {
        middle
    }
}

/// All pictures of one mood of the cloud, below each other in one bitmap. Each
/// is drawn when it is needed for the first time and then used again. Drawing
/// them anew each time took a quarter of a processor core.
struct Film {
    mood: Mood,
    scale: f32,
    canvas: Canvas,
    /// One bit for each picture.
    drawn: u64,
}

impl Film {
    fn new(mood: Mood, scale: f32) -> Result<Self> {
        let (width, height) = cloud_size(scale);
        Ok(Self {
            mood,
            scale,
            canvas: Canvas::new(width, height * CLOUD_PICTURES)?,
            drawn: 0,
        })
    }

    /// Returns where the picture for this moment starts.
    fn picture(&mut self, painter: &Painter, seconds: f32) -> Result<i32> {
        let part = (seconds / CLOUD_LOOP).rem_euclid(1.0);
        let number = (part * CLOUD_PICTURES as f32) as i32 % CLOUD_PICTURES;
        let top = number * cloud_size(self.scale).1;
        if self.drawn & (1 << number) == 0 {
            let seconds = number as f32 / CLOUD_PICTURES as f32 * CLOUD_LOOP;
            painter.cloud(&self.canvas, top, self.mood, seconds, self.scale)?;
            self.drawn |= 1 << number;
        }
        Ok(top)
    }
}

/// What happens to clicks on a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clicks {
    GoThrough,
    Stop,
    Answer,
    Talk,
}

/// One window.
struct Layer {
    window: HWND,
    is_shown: bool,
}

impl Layer {
    fn open(clicks: Clicks, is_hidden_from_capture: bool) -> Result<Self> {
        let mut style = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        if clicks == Clicks::GoThrough {
            style |= WS_EX_TRANSPARENT;
        }
        let class = match clicks {
            Clicks::Answer => BOX_CLASS,
            Clicks::Talk => CLOUD_CLASS,
            Clicks::GoThrough | Clicks::Stop => CLASS,
        };
        // SAFETY: the class is registered, and the window is ours to destroy.
        let window = unsafe {
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            CreateWindowExW(
                WINDOW_EX_STYLE(style.0),
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(module),
                None,
            )?
        };
        let layer = Self {
            window,
            is_shown: false,
        };
        if is_hidden_from_capture {
            // SAFETY: our own window. If this fails, the window is destroyed.
            unsafe { SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) }?;
        }
        Ok(layer)
    }

    /// Puts a picture on the screen, in one step with its place and size. The
    /// picture starts at `from` in the canvas.
    fn show(
        &mut self,
        canvas: &Canvas,
        from: i32,
        (left, top): (i32, i32),
        (width, height): (i32, i32),
    ) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let place = POINT { x: left, y: top };
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let from = POINT { x: 0, y: from };
        // SAFETY: everything outlives the call, and the canvas holds a picture
        // of this size there.
        unsafe {
            UpdateLayeredWindow(
                self.window,
                None,
                Some(&place),
                Some(&size),
                Some(canvas.dc()),
                Some(&from),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
            if !self.is_shown {
                let _ = ShowWindow(self.window, SW_SHOWNOACTIVATE);
                self.is_shown = true;
            }
        }
        Ok(())
    }

    fn hide(&mut self) {
        if self.is_shown {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            self.is_shown = false;
        }
    }

    /// Other windows may ask to be on top too.
    fn raise(&self) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: our own window.
        let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        // SAFETY: we made this window on this thread and destroy it once.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

/// The box that is open now. It takes the place of the dock and the pointer.
struct Card {
    /// `None` for a message.
    question: Option<Arc<Question>>,
    plan: CardPlan,
    presses: Presses,
    place: (i32, i32),
    hover: Option<Spot>,
    /// What is on the screen.
    drawn: Option<CardView>,
}

/// Everything on the screen. Lives on the overlay thread.
struct Scene {
    painter: Painter,
    cloud: Layer,
    label: Layer,
    button: Layer,
    pointer: Layer,
    /// The window of the box.
    sheet: Layer,
    /// The window of the marks, as large as the display.
    board: Layer,
    marked: Arc<Vec<Mark>>,
    card: Option<Card>,
    /// For everything but the cloud. Windows keeps a copy of what it shows.
    canvas: Canvas,
    pointer_canvas: Canvas,
    films: Vec<Film>,
    look: Look,
    /// The user may have turned animations off in Windows.
    is_still: bool,
    start: Instant,
    display: Display,
    seen: Option<Wanted>,
    plan: Option<DockPlan>,
    /// Where the dock is on the screen.
    dock: (i32, i32),
    cloud_drawn: Instant,
    pointer_drawn: Instant,
    /// Where the pointer is. `None` until the agent needs it.
    tip: Option<Point>,
    flight: Option<Flight>,
    /// A click that waits until the pointer has arrived.
    click_is_due: bool,
    /// The keys for yes were pressed.
    yes_is_due: bool,
    click: Option<Instant>,
    mouse: HiddenMouse,
}

impl Scene {
    fn open(look: Look, is_hidden_from_capture: bool, cloud: Clicks) -> Result<Self> {
        // SAFETY: only concerns this thread, which is ours.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        register_class()?;
        let now = Instant::now();
        Ok(Self {
            painter: Painter::new(look.colour, apps_are_dark())?,
            pointer: Layer::open(Clicks::GoThrough, is_hidden_from_capture)?,
            cloud: Layer::open(cloud, is_hidden_from_capture)?,
            label: Layer::open(Clicks::GoThrough, is_hidden_from_capture)?,
            button: Layer::open(Clicks::Stop, is_hidden_from_capture)?,
            sheet: Layer::open(Clicks::Answer, is_hidden_from_capture)?,
            board: Layer::open(Clicks::GoThrough, is_hidden_from_capture)?,
            marked: Arc::default(),
            card: None,
            canvas: Canvas::new(1, 1)?,
            pointer_canvas: Canvas::new(1, 1)?,
            films: Vec::new(),
            look,
            is_still: animations_are_off(),
            start: now,
            display: Display::main(),
            seen: None,
            plan: None,
            dock: (0, 0),
            cloud_drawn: now,
            pointer_drawn: now,
            tip: None,
            flight: None,
            click_is_due: false,
            yes_is_due: false,
            click: None,
            mouse: HiddenMouse::default(),
        })
    }

    /// Runs until the agent is done with it.
    fn run(&mut self, shared: &Shared) -> Result<()> {
        loop {
            let wanted = shared.wanted().clone();
            if wanted.is_over {
                return Ok(());
            }
            self.draw_marks(&wanted.marks)?;
            let now = Instant::now();
            let is_new = self.follow(wanted, now)? | self.hear(now);
            self.draw_card(now)?;
            self.draw_cloud(now, is_new)?;
            self.draw_pointer(now, is_new)?;
            self.mouse
                .set(self.has_pointer() && self.is_agents_mouse(now));
            self.rest(shared, now);
        }
    }

    fn draw_marks(&mut self, marks: &Arc<Vec<Mark>>) -> Result<()> {
        if Arc::ptr_eq(marks, &self.marked) {
            return Ok(());
        }
        self.marked = marks.clone();
        let Some(first) = marks.first() else {
            self.board.hide();
            return Ok(());
        };
        let place = match first {
            Mark::Circle(area) | Mark::Box(area) => ScreenPoint {
                x: area.left + area.width as i32 / 2,
                y: area.top + area.height as i32 / 2,
            },
            Mark::Arrow { to, .. } => *to,
            Mark::Text { at, .. } => *at,
        };
        let Display { area, scale } = Display::at(place.x, place.y);
        // As large as the display, so it is not kept. Windows has a copy.
        let mut canvas = Canvas::new(1, 1)?;
        self.painter.marks(&mut canvas, marks, area, scale)?;
        let size = (area.width as i32, area.height as i32);
        self.board.show(&canvas, 0, (area.left, area.top), size)?;
        // The question and the stop button stay above it.
        for layer in [
            &self.board,
            &self.sheet,
            &self.cloud,
            &self.label,
            &self.button,
            &self.pointer,
        ] {
            layer.raise();
        }
        Ok(())
    }

    /// Returns whether something must be drawn at once.
    fn follow(&mut self, wanted: Wanted, now: Instant) -> Result<bool> {
        let seen = self.seen.as_ref();
        let same_target = seen.is_some_and(|seen| seen.target == wanted.target);
        let same_words = seen.is_some_and(|seen| seen.says_the_same(&wanted));
        if seen.is_some_and(|seen| seen.clicks != wanted.clicks) {
            self.click_is_due = true;
        }
        self.yes_is_due |= seen.is_some_and(|seen| seen.yes_keys != wanted.yes_keys);
        let target = wanted.target.filter(|_| !same_target);
        self.seen = Some(wanted);
        if same_target && same_words {
            return Ok(false);
        }

        let before = self.display;
        if let Some((x, y)) = target {
            self.display = Display::at(x, y);
        }
        let scale = self.display.scale;
        self.films
            .retain(|film| film.scale == scale || film.scale == scale * ICON);
        if !same_words || self.display != before {
            self.open_card(now)?;
        }
        if !same_words || self.display != before || self.dock_place() != self.dock {
            self.draw_label()?;
        }
        if let Some((x, y)) = target {
            let to = Point {
                x: x as f32,
                y: y as f32,
            };
            // The first time, the pointer comes out of the cloud.
            let from = self.tip.unwrap_or_else(|| self.cloud_middle());
            let flies = !self.is_still && self.card.is_none();
            let distance = (to.x - from.x).hypot(to.y - from.y) / scale;
            let time = self.look.speed.time(distance);
            self.flight = flies.then(|| Flight::new(from, to, time, now));
            self.tip = Some(if flies { from } else { to });
        }
        Ok(true)
    }

    fn dock_place(&self) -> (i32, i32) {
        let area = self.display.area;
        let target = self.seen.as_ref().and_then(|wanted| wanted.target);
        let left = self.plan.as_ref().map_or(area.left, |plan| {
            dock_left(area, plan.width, plan.height, target)
        });
        (left, area.top)
    }

    /// Opens the box if there is something to say or to ask, or closes it.
    fn open_card(&mut self, now: Instant) -> Result<()> {
        self.yes_is_due = false;
        TOUCHES.take();
        let Some(wanted) = &self.seen else {
            return Ok(());
        };
        let (question, scale) = (wanted.question.clone(), self.display.scale);
        let plan = match &question {
            Some(question) => self.painter.plan_question(&question.prompt, scale)?,
            None if wanted.mood == Mood::Speaking => {
                self.painter.plan_message(wanted.label.expose(), scale)?
            }
            None => {
                // First off the screen. `ask` waits until the question is gone.
                self.sheet.hide();
                self.card = None;
                return Ok(());
            }
        };
        // The pointer comes back where it was going.
        if let (Some(_), Some((x, y))) = (self.flight.take(), wanted.target) {
            self.tip = Some(Point {
                x: x as f32,
                y: y as f32,
            });
        }
        (self.click, self.click_is_due) = (None, false);
        self.label.hide();
        self.button.hide();
        self.pointer.hide();
        let area = self.display.area;
        self.card = Some(Card {
            question,
            presses: Presses::new(plan.pages(), now),
            place: (dock_left(area, plan.width, plan.height, None), area.top),
            plan,
            hover: None,
            drawn: None,
        });
        Ok(())
    }

    /// Reacts to what the user did with the box. Returns whether it closed.
    fn hear(&mut self, now: Instant) -> bool {
        let touches = TOUCHES.take();
        let yes_keys = std::mem::take(&mut self.yes_is_due);
        let Some(card) = &mut self.card else {
            return false;
        };
        let mut heard = Vec::new();
        for touch in touches {
            let spot = card.plan.spot_at(touch.x, touch.y);
            match touch.message {
                WM_LBUTTONDOWN => card.presses.mouse_down(spot, touch.is_real, now),
                WM_LBUTTONUP => heard.extend(card.presses.mouse_up(spot, touch.is_real, now)),
                WM_MOUSELEAVE => card.hover = None,
                _ => card.hover = spot,
            }
        }
        IS_HOT.set(card.hover.is_some());
        if yes_keys {
            heard.extend(card.presses.yes(ConfirmedBy::KeyPress, now));
        }
        for heard in heard {
            let answer = match heard {
                Heard::NextPage => continue,
                Heard::Yes(by) => Ok(by),
                Heard::No => Err(Declined::No),
                Heard::Stop => {
                    press_stop();
                    Err(Declined::Stopped)
                }
                Heard::Close => {
                    self.sheet.hide();
                    self.card = None;
                    return true;
                }
            };
            if let Some(question) = &card.question {
                // Fails only if nobody waits any more.
                let _ = question.reply.send(answer);
            }
        }
        false
    }

    fn draw_card(&mut self, now: Instant) -> Result<()> {
        let Some(card) = &mut self.card else {
            return Ok(());
        };
        let left = card.question.as_ref().map_or(Duration::ZERO, |question| {
            question.until.saturating_duration_since(now)
        });
        let view = CardView {
            page: card.presses.page(),
            is_armed: card.presses.is_armed(now),
            seconds_left: left.as_secs(),
            hover: card.hover,
        };
        if card.drawn == Some(view) {
            return Ok(());
        }
        let is_first = card.drawn.replace(view).is_none();
        let prompt = card.question.as_ref().map(|question| &question.prompt);
        let scale = self.display.scale;
        self.painter
            .card(&mut self.canvas, &card.plan, prompt, view, scale)?;
        let size = (card.plan.width, card.plan.height);
        self.sheet.show(&self.canvas, 0, card.place, size)?;
        if is_first {
            self.sheet.raise();
            self.cloud.raise();
        }
        Ok(())
    }

    fn cloud_middle(&self) -> Point {
        let (left, top) = self.dock;
        let width = self.plan.as_ref().map_or(0, |plan| plan.width);
        Point {
            x: left as f32 + width as f32 / 2.0,
            y: top as f32 + 40.0 * self.display.scale,
        }
    }

    fn mood(&self) -> Mood {
        match (&self.seen, &self.card) {
            (_, Some(card)) if card.question.is_some() => Mood::Waiting,
            // The user closed the message.
            (Some(wanted), None) if wanted.mood == Mood::Speaking => Mood::Ready,
            (Some(wanted), _) => wanted.mood,
            (None, _) => Mood::Ready,
        }
    }

    fn seconds(&self, now: Instant) -> f32 {
        if self.is_still {
            return 0.4;
        }
        (now - self.start).as_secs_f32()
    }

    /// Draws the label and the stop button. Both stay as they are until the
    /// words or the place change.
    fn draw_label(&mut self) -> Result<()> {
        let Some(wanted) = &self.seen else {
            return Ok(());
        };
        let (mood, scale) = (wanted.mood, self.display.scale);
        let plan = self.painter.plan_dock(mood, wanted.label.expose(), scale)?;
        if self.card.is_some() {
            self.plan = Some(plan);
            self.dock = self.dock_place();
            return Ok(());
        }
        let size = (plan.width, plan.height - plan.label_top);
        let (button, label_top) = (plan.button, plan.label_top);
        self.painter.label(&mut self.canvas, &plan, mood, scale)?;
        self.plan = Some(plan);
        self.dock = self.dock_place();
        let (left, top) = self.dock;
        self.label
            .show(&self.canvas, 0, (left, top + label_top), size)?;

        if let Some(middle) = button {
            let size = (BUTTON_AREA * scale).ceil() as i32;
            let place = (
                left + middle.x as i32 - size / 2,
                top + middle.y as i32 - size / 2,
            );
            self.painter.button(&mut self.canvas, scale)?;
            self.button.show(&self.canvas, 0, place, (size, size))?;
        } else {
            self.button.hide();
        }
        for layer in [&self.cloud, &self.label, &self.button, &self.pointer] {
            layer.raise();
        }
        Ok(())
    }

    /// Whether it is time for the next picture of something that moves slowly.
    fn is_due(&self, last: Instant, now: Instant) -> bool {
        // A wait may end a moment early.
        let pause = CLOUD_PAUSE - Duration::from_millis(5);
        !self.is_still && self.mood().is_animated() && now - last >= pause
    }

    fn draw_cloud(&mut self, now: Instant, is_new: bool) -> Result<()> {
        let Some(plan) = self
            .plan
            .as_ref()
            .filter(|_| is_new || self.is_due(self.cloud_drawn, now))
        else {
            return Ok(());
        };
        let (mood, seconds, mut scale) = (self.mood(), self.seconds(now), self.display.scale);
        let mut place = (
            self.dock.0 + (plan.width - cloud_size(scale).0) / 2,
            self.dock.1,
        );
        // The cloud is also the sign of the box.
        if let Some(card) = &self.card {
            scale *= ICON;
            let (left, top) = card.plan.icon;
            place = (card.place.0 + left, card.place.1 + top);
        }
        let size = cloud_size(scale);
        let known = self
            .films
            .iter()
            .position(|film| film.mood == mood && film.scale == scale);
        let number = known.unwrap_or(self.films.len());
        if known.is_none() {
            self.films.push(Film::new(mood, scale)?);
        }
        let film = &mut self.films[number];
        let from = film.picture(&self.painter, seconds)?;
        self.cloud.show(&film.canvas, from, place, size)?;
        self.cloud_drawn = now;
        Ok(())
    }

    fn draw_pointer(&mut self, now: Instant, is_new: bool) -> Result<()> {
        let Some(tip) = self.tip.filter(|_| self.card.is_none()) else {
            return Ok(());
        };
        let mood = self.mood();
        if mood == Mood::Stopped {
            (self.flight, self.click, self.click_is_due) = (None, None, false);
            self.pointer.hide();
            return Ok(());
        }
        let has_arrived = self.flight.as_ref().is_none_or(|f| f.has_arrived(now));
        if self.click_is_due && has_arrived {
            self.click_is_due = false;
            self.click = (!self.is_still).then_some(now);
        }
        let is_slow = mood == Mood::Typing && self.is_due(self.pointer_drawn, now);
        if !is_new && !is_slow && !self.is_moving() {
            return Ok(());
        }

        let tip = self.flight.as_ref().map_or(tip, |flight| flight.head(now));
        self.tip = Some(tip);
        let since_click = self.click.map(|click| now - click);
        let view = PointerView {
            mood,
            tip,
            lean: self.flight.as_ref().map_or(0.0, |flight| flight.lean(now)),
            is_pressed: since_click.is_some_and(|time| time < PRESS),
            tail: self
                .flight
                .as_ref()
                .map_or_else(Vec::new, |flight| flight.tail(now)),
            puff: since_click
                .map(|time| time.as_secs_f32() / PUFF.as_secs_f32())
                .filter(|part| *part < 1.0),
        };
        // Forget these only now, so that the last picture is drawn without them.
        self.flight = self.flight.take().filter(|flight| !flight.is_over(now));
        self.click = self.click.filter(|click| now - *click < PUFF);

        let (seconds, scale) = (self.seconds(now), self.display.scale);
        self.painter
            .pointer(&mut self.pointer_canvas, &view, seconds, scale)?;
        let [left, top, right, bottom] = view.area(scale);
        let size = (right - left, bottom - top);
        self.pointer
            .show(&self.pointer_canvas, 0, (left, top), size)?;
        self.pointer_drawn = now;
        Ok(())
    }

    /// Whether the agent's pointer is on the screen.
    fn has_pointer(&self) -> bool {
        let is_at_work = matches!(self.mood(), Mood::Thinking | Mood::Working | Mood::Typing);
        self.tip.is_some() && self.card.is_none() && is_at_work
    }

    fn is_agents_mouse(&self, now: Instant) -> bool {
        let owner = self.seen.as_ref().and_then(|seen| seen.owner.as_ref());
        owner.is_some_and(|owner| owner.is_agent(now))
    }

    fn is_moving(&self) -> bool {
        self.flight.is_some() || self.click.is_some()
    }

    /// Waits until there is something to do. Uses no processor time while the
    /// agent is idle.
    fn rest(&self, shared: &Shared, now: Instant) {
        let limit = if self.is_moving() {
            // SAFETY: takes nothing. Returns when the next picture is due.
            if unsafe { DwmFlush() }.is_err() {
                thread::sleep(Duration::from_millis(15));
            }
            0
        } else if self.mood().is_animated() && !self.is_still {
            let spent = now.elapsed();
            CLOUD_PAUSE.saturating_sub(spent).as_millis() as u32
        } else if self.card.as_ref().is_some_and(|c| c.question.is_some()) {
            // The time that is left changes even without animations.
            200
        } else if self.has_pointer() && self.is_agents_mouse(now) {
            // The task can end, and the user can take the mouse.
            CLOUD_PAUSE.as_millis() as u32
        } else {
            INFINITE
        };
        let mut message = MSG::default();
        // SAFETY: the handle lives as long as `shared`, and `message` is valid
        // for writing.
        unsafe {
            let events = [shared.changed];
            MsgWaitForMultipleObjectsEx(Some(&events), limit, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }
}

const CLASS: PCWSTR = w!("SkymittOverlay");
/// The box has a class of its own, because clicks on it mean something else.
const BOX_CLASS: PCWSTR = w!("SkymittBox");
/// A cloud that can be clicked.
const CLOUD_CLASS: PCWSTR = w!("SkymittCloud");

fn register_class() -> Result<()> {
    let classes: [(PCWSTR, WNDPROC, PCWSTR); 3] = [
        (CLASS, Some(on_message), IDC_HAND),
        (BOX_CLASS, Some(on_box_message), IDC_ARROW),
        (CLOUD_CLASS, Some(on_cloud_message), IDC_HAND),
    ];
    for (name, procedure, cursor) in classes {
        // SAFETY: the callbacks have the right signature and live as long as
        // the program. Registering twice is an error that does no harm.
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: procedure,
                hInstance: GetModuleHandleW(None)?.into(),
                hCursor: LoadCursorW(None, cursor)?,
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassW(&class);
        }
    }
    Ok(())
}

thread_local! {
    /// Windows calls `on_message` on the overlay thread.
    static ON_STOP: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    /// Windows calls `on_cloud_message` there too.
    static ON_TALK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    /// What the mouse did on the box since the last look.
    static TOUCHES: RefCell<Vec<Touch>> = const { RefCell::new(Vec::new()) };
    /// Whether the mouse is on one of its buttons.
    static IS_HOT: Cell<bool> = const { Cell::new(false) };
}

struct Touch {
    message: u32,
    x: i32,
    y: i32,
    /// False if a program sent it.
    is_real: bool,
}

/// The agent must not go on without a cursor if our own code fails.
struct StopOnPanic;

impl Drop for StopOnPanic {
    fn drop(&mut self) {
        if thread::panicking() {
            press_stop();
        }
    }
}

fn press_stop() {
    ON_STOP.with_borrow(|stop| {
        if let Some(stop) = stop {
            stop();
        }
    });
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // Only the stop button gets mouse messages.
        WM_LBUTTONDOWN => {
            press_stop();
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: passes on exactly what we were given.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

unsafe extern "system" fn on_cloud_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN => {
            if is_from_a_person() {
                ON_TALK.with_borrow(|talk| {
                    if let Some(talk) = talk {
                        talk();
                    }
                });
            }
            LRESULT(0)
        }
        // SAFETY: passes on exactly what we were given.
        _ => unsafe { on_message(window, message, wparam, lparam) },
    }
}

unsafe extern "system" fn on_box_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
            if message == WM_MOUSEMOVE {
                let mut leave = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                // SAFETY: `leave` is valid and names our own window. If this
                // fails, a button only stays highlighted.
                let _ = unsafe { TrackMouseEvent(&mut leave) };
            }
            // Two signed 16-bit numbers.
            let (x, y) = (lparam.0 as i16, (lparam.0 >> 16) as i16);
            TOUCHES.with_borrow_mut(|touches| {
                touches.push(Touch {
                    message,
                    x: x.into(),
                    y: y.into(),
                    is_real: is_from_a_person(),
                });
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let cursor = if IS_HOT.get() { IDC_HAND } else { IDC_ARROW };
            // SAFETY: both are cursors that Windows owns.
            unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
            LRESULT(1)
        }
        // SAFETY: passes on exactly what we were given.
        _ => unsafe { on_message(window, message, wparam, lparam) },
    }
}

/// Whether the current message comes from a real mouse. Messages that another
/// program posts or injects do not count.
fn is_from_a_person() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    // SAFETY: `source` is valid for writing.
    let is_known = unsafe { GetCurrentInputMessageSource(&mut source) };
    is_known.is_ok() && source.originId == IMO_HARDWARE
}

fn animations_are_off() -> bool {
    let mut is_on = BOOL(1);
    // SAFETY: this setting is one BOOL, and `is_on` is valid for writing.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut is_on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    !is_on.as_bool()
}

fn apps_are_dark() -> bool {
    let mut is_light = 1_u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the pointer and size describe `is_light`. It keeps its value if
    // the setting is missing.
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut is_light).cast()),
            Some(&mut size),
        )
    };
    is_light == 0
}

#[cfg(test)]
impl Overlay {
    /// Tests must see the cursor in a screenshot to know that it is there.
    pub(crate) fn start_visible_to_capture(stop: impl Fn() + Send + 'static) -> Self {
        Self::open(Look::default(), false, stop, None).expect("an overlay")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: ScreenRect = ScreenRect {
        left: -1366,
        top: 0,
        width: 1366,
        height: 768,
    };

    #[test]
    fn the_dock_is_in_the_middle_and_makes_room_for_a_click() {
        let middle = dock_left(AREA, 300, 120, None);
        assert_eq!(middle, -833);
        assert_eq!(dock_left(AREA, 300, 120, Some((-700, 600))), middle);
        for target in [(-833, 10), (-700, 60), (-540, 100)] {
            let left = dock_left(AREA, 300, 120, Some(target));
            assert!(left > target.0, "{target:?} is still covered");
            assert!(left + 300 <= 0, "the dock left the display");
        }
    }
}
