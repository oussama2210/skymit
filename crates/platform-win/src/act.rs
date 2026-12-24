//! Looks at the target again and acts at once, in one job on the reader's
//! thread. The screen may have changed since the gate saw it.

use std::thread;
use std::time::{Duration, Instant};

use skymitt_core::{
    ActionInProgress, Button, Click, Direction, Element, Play, Role, ScreenPoint, ScreenRect,
};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTogglePattern, IUIAutomationValuePattern, UIA_E_TIMEOUT, UIA_InvokePatternId,
    UIA_PATTERN_ID, UIA_SelectionItemPatternId, UIA_TogglePatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOUSE_EVENT_FLAGS, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};
use windows::core::{BSTR, Interface, Result as WinResult};

use crate::events::{self, Batch, Desktop};
use crate::executor::{ActError, Problem};
use crate::inject::{Injector, Sent};
use crate::reader::{Latest, Session, Turn};
use crate::tree::Node;
use crate::watch::is_down;
use crate::window;

type Done = Result<(), ActError>;

/// What an app offers to do itself, without the mouse.
enum Offer {
    Invoke(IUIAutomationInvokePattern),
    Toggle(IUIAutomationTogglePattern),
    Select(IUIAutomationSelectionItemPattern),
}

impl Offer {
    fn of(element: &IUIAutomationElement, role: Role) -> Option<Self> {
        match role {
            Role::Button | Role::Link | Role::MenuItem => {
                pattern(element, UIA_InvokePatternId).map(Self::Invoke)
            }
            Role::CheckBox => pattern(element, UIA_TogglePatternId).map(Self::Toggle),
            Role::RadioButton | Role::Tab => {
                pattern(element, UIA_SelectionItemPatternId).map(Self::Select)
            }
            _ => None,
        }
    }

    fn accept(&self) -> WinResult<()> {
        // SAFETY: the pattern is valid. If the app is gone, this is an error.
        unsafe {
            match self {
                Self::Invoke(p) => p.Invoke(),
                Self::Toggle(p) => p.Toggle(),
                Self::Select(p) => p.Select(),
            }
        }
    }
}

fn pattern<T: Interface>(element: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> {
    // SAFETY: Windows checks that the object really is a `T`. A missing pattern
    // is an error.
    unsafe { element.GetCurrentPatternAs(id) }.ok()
}

/// The last check before anything happens.
fn permit(action: &ActionInProgress, turn: &Turn) -> Done {
    if !turn.take() {
        return Err(Problem::NoAnswer.into());
    }
    action.next_batch()?;
    Ok(())
}

pub(crate) fn click(
    session: &Session,
    action: &ActionInProgress,
    click: Click,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    let (latest, element, node) = target(session, action)?;
    if !node.state.enabled {
        return Err(Problem::Disabled.into());
    }
    if click == Click::Single
        && let Some(offer) = Offer::of(element, node.role)
    {
        permit(action, turn)?;
        // After a failure, never try again with the mouse: it may have worked.
        return offer.accept().map_err(|_| Problem::NoAnswer.maybe_done());
    }

    let point = middle(node.bounds).ok_or(Problem::Covered)?;
    let batch = events::click(click, point.x, point.y, &desktop()).ok_or(Problem::Covered)?;
    if !window::is_at(latest.window, point) || !session.uia.is_hit(element, point).unwrap_or(false)
    {
        return Err(Problem::Covered.into());
    }
    send(action, turn, injector, &[batch])
}

/// Puts the mouse over the target.
pub(crate) fn hover(
    session: &Session,
    action: &ActionInProgress,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    let judged = action.target().ok_or(Problem::Gone)?;
    let point = reachable(session, action, judged)?;
    let batch = events::hover(point.x, point.y, &desktop()).ok_or(Problem::Covered)?;
    send(action, turn, injector, &[batch])
}

/// Holds the mouse button on one element and lets go on the target.
pub(crate) fn drag(
    session: &Session,
    action: &ActionInProgress,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    let judged = action.moved().ok_or(Problem::Gone)?;
    let from = reachable(session, action, judged)?;
    let judged = action.target().ok_or(Problem::Gone)?;
    let to = reachable(session, action, judged)?;
    let (parts, release) = events::drag(&[from, to].map(place_of), Button::Left, &desktop())
        .ok_or(Problem::Covered)?;
    begin_input(action, turn)?;
    pull(action, &parts, release, turn, injector)
}

fn place_of(point: POINT) -> ScreenPoint {
    ScreenPoint {
        x: point.x,
        y: point.y,
    }
}

/// Sends parts of a drag. The button is held from the first part to the last.
fn pull(
    action: &ActionInProgress,
    parts: &[Batch],
    release: MOUSE_EVENT_FLAGS,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    /// Programs miss a drag that is too fast.
    const PAUSE: Duration = Duration::from_millis(15);
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            thread::sleep(PAUSE);
        }
        let result = match action.next_batch() {
            Err(stopped) => Err(stopped.into()),
            Ok(_) if Instant::now() >= turn.deadline() => Err(Problem::NoAnswer),
            Ok(_) => match injector.drag(part, release) {
                Sent::All => Ok(()),
                Sent::Nothing | Sent::Part => Err(Problem::Blocked),
            },
        };
        if let Err(problem) = result {
            // Lets go wherever the mouse is now.
            injector.release_all();
            return Err(ActError {
                problem,
                may_have_acted: i > 0,
            });
        }
    }
    Ok(())
}

/// Clicks a place, or only puts the mouse there without a `click`.
pub(crate) fn at_point(
    session: &Session,
    action: &ActionInProgress,
    point: ScreenPoint,
    click: Option<Click>,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    check_point(session, action, point, action.target())?;
    let batch = match click {
        Some(click) => events::click(click, point.x, point.y, &desktop()),
        None => events::hover(point.x, point.y, &desktop()),
    };
    send(action, turn, injector, &[batch.ok_or(Problem::Covered)?])
}

/// The checks before a line is drawn with the mouse. Returns its parts.
pub(crate) fn plan_stroke(
    session: &Session,
    action: &ActionInProgress,
    path: &[ScreenPoint],
    button: Button,
) -> Result<(Vec<Batch>, MOUSE_EVENT_FLAGS), ActError> {
    let (Some(start), Some(end)) = (path.first(), path.last()) else {
        return Err(Problem::Unsupported.into());
    };
    check_point(session, action, *start, action.moved())?;
    check_point(session, action, *end, action.target())?;
    let latest = latest(session, action)?;
    let is_inside = |p: &ScreenPoint| window::is_at(latest.window, POINT { x: p.x, y: p.y });
    if !path.iter().all(is_inside) {
        return Err(Problem::Covered.into());
    }
    Ok(events::drag(path, button, &desktop()).ok_or(Problem::Covered)?)
}

/// Draws some parts of the line. The window must stay the same.
pub(crate) fn stroke(
    session: &Session,
    action: &ActionInProgress,
    parts: &[Batch],
    release: MOUSE_EVENT_FLAGS,
    is_first: bool,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    let latest = latest(session, action)?;
    if is_first {
        begin_input(action, turn)?;
    } else {
        // A new window could have opened under the mouse.
        if !window::is_in_front(latest.window) {
            return Err(Problem::Covered.into());
        }
        permit(action, turn)?;
    }
    pull(action, parts, release, turn, injector)
}

/// The gate judged a place by the last snapshot, which can be incomplete or
/// old. So whatever has a name there now must be what the gate knew. Without
/// this, a delete button that the snapshot missed would get no question.
fn check_point(
    session: &Session,
    action: &ActionInProgress,
    point: ScreenPoint,
    judged: Option<&Element>,
) -> Done {
    let latest = latest(session, action)?;
    let point = POINT {
        x: point.x,
        y: point.y,
    };
    if !window::is_at(latest.window, point) {
        return Err(Problem::Covered.into());
    }
    let chain = session.uia.chain_at(point).map_err(|_| Problem::NoAnswer)?;
    let is_control = |node: &&Node| node.role != Role::Other;
    let inner = chain.first();
    if inner
        .into_iter()
        .chain(chain.iter().find(is_control))
        .any(|n| n.state.is_password)
    {
        return Err(Problem::Password.into());
    }
    // The innermost one counts. The window around it is always known.
    let has_name = |node: &&Node| is_control(node) && !node.name.trim().is_empty();
    if let Some(inner) = chain.iter().find(has_name) {
        let known = judged.and_then(|e| latest.names.get((e.id.0 as usize).wrapping_sub(1)));
        if known.is_none_or(|known| *known != inner.name) {
            return Err(Problem::Changed.into());
        }
    }
    Ok(())
}

/// The middle of an element, if the mouse really reaches it there.
fn reachable(
    session: &Session,
    action: &ActionInProgress,
    judged: &Element,
) -> Result<POINT, ActError> {
    let (latest, element, node) = still_there(session, action, judged)?;
    let point = middle(node.bounds).ok_or(Problem::Covered)?;
    if !window::is_at(latest.window, point) || !session.uia.is_hit(element, point).unwrap_or(false)
    {
        return Err(Problem::Covered.into());
    }
    Ok(point)
}

/// What the executor needs to play without this thread.
pub(crate) struct Stage {
    /// The window that must stay in front.
    window: usize,
    pub desktop: Desktop,
}

impl Stage {
    pub(crate) fn is_in_front(&self) -> bool {
        window::is_in_front(HWND(self.window as *mut _))
    }
}

/// The checks before and during a sequence of keys and mouse buttons. They do
/// nothing themselves.
pub(crate) fn check_play(
    session: &mut Session,
    action: &ActionInProgress,
    play: &Play,
    is_first: bool,
) -> Result<Stage, ActError> {
    if is_first && user_holds_something() {
        return Err(Problem::KeyHeld.into());
    }
    if play.uses_keys() {
        check_focus(session, action, is_first)?;
    }
    if let Some(spot) = &play.at {
        check_point(session, action, spot.point, action.target())?;
    }
    let latest = latest(session, action)?;
    if !window::is_in_front(latest.window) {
        return Err(Problem::FocusMoved.into());
    }
    if play.uses_mouse() && play.at.is_none() {
        check_captured(session)?;
    }
    Ok(Stage {
        window: latest.window.0 as usize,
        desktop: desktop(),
    })
}

/// Without a place, a mouse button may only go to a game that has taken the
/// pointer. Nobody has judged what else could be under it.
fn check_captured(session: &Session) -> Done {
    let point = window::hidden_pointer().ok_or(Problem::PointerFree)?;
    // Windows also hides the pointer while somebody types.
    let chain = session.uia.chain_at(point).map_err(|_| Problem::NoAnswer)?;
    match chain.iter().find(|node| node.role != Role::Other) {
        Some(node) if node.state.is_password => Err(Problem::Password.into()),
        Some(_) => Err(Problem::PointerFree.into()),
        None => Ok(()),
    }
}

/// Turns the wheel over the target, or over the middle of the window.
pub(crate) fn scroll(
    session: &Session,
    action: &ActionInProgress,
    direction: Direction,
    steps: u8,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    let point = if let Some(judged) = action.target() {
        reachable(session, action, judged)?
    } else {
        let latest = latest(session, action)?;
        let point = window::middle_of(latest.window).ok_or(Problem::Gone)?;
        if !window::is_at(latest.window, point) {
            return Err(Problem::Covered.into());
        }
        point
    };
    let batches =
        events::scroll(direction, steps, point.x, point.y, &desktop()).ok_or(Problem::Covered)?;
    send(action, turn, injector, &batches)
}

fn middle(b: ScreenRect) -> Option<POINT> {
    let half = |from: i32, size: u32| i32::try_from(i64::from(from) + i64::from(size) / 2).ok();
    Some(POINT {
        x: half(b.left, b.width)?,
        y: half(b.top, b.height)?,
    })
}

pub(crate) fn set_text(
    session: &Session,
    action: &ActionInProgress,
    text: &str,
    turn: &Turn,
) -> Done {
    let (_, element, node) = target(session, action)?;
    if !node.state.enabled {
        return Err(Problem::Disabled.into());
    }
    if !matches!(node.role, Role::Edit | Role::Document | Role::ComboBox) {
        return Err(Problem::Unsupported.into());
    }
    let value: IUIAutomationValuePattern =
        pattern(element, UIA_ValuePatternId).ok_or(Problem::Unsupported)?;
    let text = BSTR::from(text);
    permit(action, turn)?;
    // SAFETY: the pattern and the string are valid.
    unsafe { value.SetValue(&text) }.map_err(|_| Problem::NoAnswer.maybe_done())
}

/// Whether the focus is in a text field that takes new text. Games, calculators
/// and terminals have none, and get their text as keys.
pub(crate) fn takes_paste(
    session: &mut Session,
    action: &ActionInProgress,
) -> Result<bool, ActError> {
    check_focus(session, action, true)?;
    let field = session.typing_into.as_ref();
    let value: Option<IUIAutomationValuePattern> =
        field.and_then(|field| pattern(field, UIA_ValuePatternId));
    Ok(value.is_some_and(|value| {
        // SAFETY: the pattern is valid. If the app is gone, this is an error.
        unsafe { value.CurrentIsReadOnly() }.is_ok_and(|no| !no.as_bool())
    }))
}

/// Sends a few keys to whatever has the focus, if that is still what the
/// gate judged.
pub(crate) fn keys(
    session: &mut Session,
    action: &ActionInProgress,
    batches: &[Batch],
    is_first: bool,
    turn: &Turn,
    injector: &Injector,
) -> Done {
    check_focus(session, action, is_first)?;
    send(action, turn, injector, batches)
}

/// Whether keys would go to what the gate judged.
fn check_focus(session: &mut Session, action: &ActionInProgress, is_first: bool) -> Done {
    let latest = latest(session, action)?;
    if !window::is_in_front(latest.window) {
        return Err(Problem::FocusMoved.into());
    }
    // If nobody knows the focus, it could be a password field.
    let (focus, node) = session.uia.focused().map_err(|_| Problem::FocusMoved)?;
    if node.state.is_password {
        return Err(Problem::Password.into());
    }
    let is_expected = if !is_first {
        let into = session.typing_into.as_ref();
        into.is_some_and(|e| session.uia.is_same(e, &focus))
    } else if let Some(judged) = action.target() {
        // The name may change while typing, so compare it only at first.
        session.uia.is_same(live(latest, action)?, &focus)
            && node.role == judged.role
            && node.name == judged.name.expose()
    } else {
        // The gate did not know the focus, but it judged this window.
        action
            .window()
            .is_some_and(|judged| window::title_of(latest.window) == judged.title.expose())
    };
    if !is_expected {
        return Err(Problem::FocusMoved.into());
    }
    session.typing_into = Some(focus);
    Ok(())
}

/// The last checks before the first key or mouse event.
fn begin_input(action: &ActionInProgress, turn: &Turn) -> Done {
    if user_holds_something() {
        return Err(Problem::KeyHeld.into());
    }
    permit(action, turn)
}

/// What the user holds would change the meaning of our input.
fn user_holds_something() -> bool {
    [
        VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON,
    ]
    .iter()
    .any(|vk| is_down(vk.0))
}

fn send(action: &ActionInProgress, turn: &Turn, injector: &Injector, batches: &[Batch]) -> Done {
    begin_input(action, turn)?;
    for (i, batch) in batches.iter().enumerate() {
        let failed = |problem: Problem, sent_part| ActError {
            problem,
            may_have_acted: sent_part || i > 0,
        };
        if Instant::now() >= turn.deadline() {
            return Err(failed(Problem::NoAnswer, false));
        }
        action.next_batch().map_err(|e| failed(e.into(), false))?;
        match injector.batch(batch) {
            Sent::All => {}
            Sent::Nothing => return Err(failed(Problem::Blocked, false)),
            Sent::Part => return Err(failed(Problem::Blocked, true)),
        }
    }
    Ok(())
}

/// Where the program of the judged window is on the disk.
pub(crate) fn program(session: &Session, action: &ActionInProgress) -> Result<String, ActError> {
    let latest = latest(session, action)?;
    window::program_path(latest.process).ok_or(Problem::Gone.into())
}

/// The snapshot that the gate judged, if its window is still there.
fn latest<'a>(session: &'a Session, action: &ActionInProgress) -> Result<&'a Latest, ActError> {
    let latest = session
        .latest
        .as_ref()
        .filter(|latest| Some(latest.id) == action.snapshot())
        .ok_or(Problem::OldSnapshot)?;
    let is_unchanged = |judged| window::is_unchanged(latest.window, latest.process, judged);
    if !action.window().is_some_and(is_unchanged) {
        return Err(Problem::Gone.into());
    }
    Ok(latest)
}

fn live<'a>(
    latest: &'a Latest,
    action: &ActionInProgress,
) -> Result<&'a IUIAutomationElement, ActError> {
    action
        .target()
        .and_then(|judged| live_of(latest, judged))
        .ok_or(Problem::Gone.into())
}

fn live_of<'a>(latest: &'a Latest, judged: &Element) -> Option<&'a IUIAutomationElement> {
    latest.live.get((judged.id.0 as usize).checked_sub(1)?)
}

/// The target as it is now, if it is still what the gate judged. It may have
/// moved, because we use the new position.
fn target<'a>(
    session: &'a Session,
    action: &ActionInProgress,
) -> Result<(&'a Latest, &'a IUIAutomationElement, Node), ActError> {
    still_there(session, action, action.target().ok_or(Problem::Gone)?)
}

fn still_there<'a>(
    session: &'a Session,
    action: &ActionInProgress,
    judged: &Element,
) -> Result<(&'a Latest, &'a IUIAutomationElement, Node), ActError> {
    let latest = latest(session, action)?;
    let element = live_of(latest, judged).ok_or(Problem::Gone)?;
    let node = session.uia.refresh(element).map_err(|error| {
        if error.code().0 as u32 == UIA_E_TIMEOUT {
            Problem::NoAnswer
        } else {
            Problem::Gone
        }
    })?;
    if node.state.is_password {
        return Err(Problem::Password.into());
    }
    let name = latest.names.get((judged.id.0 as usize).wrapping_sub(1));
    if node.role != judged.role || Some(&node.name) != name {
        return Err(Problem::Changed.into());
    }
    Ok((latest, element, node))
}

fn desktop() -> Desktop {
    // SAFETY: takes plain values. The reader's thread sees physical pixels.
    unsafe {
        Desktop {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            is_swapped: GetSystemMetrics(SM_SWAPBUTTON) != 0,
        }
    }
}
