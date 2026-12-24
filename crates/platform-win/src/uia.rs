//! The calls to Windows UI Automation. Used only on the reader's thread, and
//! each one gives up on a frozen app in time.

use std::time::Instant;

use skymitt_core::{ElementState, PrivateText, Role, ScreenRect};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED,
    CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::{VARIANT, VT_ARRAY, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
use windows::core::Result;

use crate::reader::Pulse;
use crate::tree::Node;
use crate::window::Target;

/// Far more than any screen shows. A safety net against an endless tree.
const MAX_NODES: usize = 5_000;

/// How far up to look from the element under the mouse.
const MAX_PARENTS: usize = 16;

/// Ends COM for this thread when dropped.
pub(crate) struct Com;

impl Com {
    pub(crate) fn start() -> Result<Self> {
        // SAFETY: called once per thread, and balanced by `drop`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }

    /// The parts of Windows that open things need this kind of thread.
    pub(crate) fn start_for_shell() -> Result<Self> {
        // SAFETY: called once per thread, and balanced by `drop`.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: balances the successful call above.
        unsafe { CoUninitialize() };
    }
}

pub(crate) struct Uia {
    automation: IUIAutomation2,
    request: IUIAutomationCacheRequest,
    /// The same properties for one element, without what is inside it.
    one_request: IUIAutomationCacheRequest,
    /// For one element and what is directly inside it, also off the screen.
    level_request: IUIAutomationCacheRequest,
    /// Tells the agent that the app still answers.
    pub pulse: Pulse,
}

/// What was read from one window and its popups.
#[derive(Default)]
pub(crate) struct Reading {
    pub nodes: Vec<Node>,
    /// The link to the app for each node.
    pub live: Vec<IUIAutomationElement>,
    /// Nodes that say they have the focus. Apps often report several.
    focus_claims: Vec<usize>,
    processes: Vec<i32>,
    /// Windows often shows a popup inside its owner too. Once is enough.
    pub windows: Vec<HWND>,
}

/// A window that is being read.
pub(crate) struct Walk {
    /// Whether nothing was left out so far.
    pub is_complete: bool,
    whole: ScreenRect,
    /// A list instead of recursion, so a deep tree cannot use up the stack.
    todo: Vec<Todo>,
}

/// An element that `Uia::go_on` still has to look at.
struct Todo {
    parent: Option<usize>,
    element: IUIAutomationElement,
    /// What is inside is already in our copy.
    is_known: bool,
    /// What the page around it shows at once.
    page: Option<ScreenRect>,
}

impl Uia {
    /// `_com` proves that COM is ready on this thread.
    pub(crate) fn new(_com: &Com, limit_ms: u32) -> Result<Self> {
        // SAFETY: COM is initialised, and all pointers come from the bindings.
        unsafe {
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            // Otherwise a frozen app can hold us for 20 seconds.
            automation.SetConnectionTimeout(limit_ms)?;
            automation.SetTransactionTimeout(limit_ms)?;

            let request = automation.CreateCacheRequest()?;
            for property in [
                UIA_BoundingRectanglePropertyId,
                UIA_ControlTypePropertyId,
                UIA_HasKeyboardFocusPropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_NativeWindowHandlePropertyId,
                UIA_NamePropertyId,
                UIA_ProcessIdPropertyId,
                UIA_RuntimeIdPropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
                UIA_ToggleToggleStatePropertyId,
                UIA_ValueIsReadOnlyPropertyId,
            ] {
                request.AddProperty(property)?;
            }
            let one_request = request.Clone()?;

            let level_request = request.Clone()?;
            level_request.AddProperty(UIA_IsOffscreenPropertyId)?;
            level_request.SetTreeFilter(&automation.ControlViewCondition()?)?;
            level_request.SetTreeScope(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;

            let on_screen = automation
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let filter =
                automation.CreateAndCondition(&automation.ControlViewCondition()?, &on_screen)?;
            request.SetTreeFilter(&filter)?;
            request.SetTreeScope(TreeScope_Subtree)?;
            Ok(Self {
                automation,
                request,
                one_request,
                level_request,
                pulse: Pulse::new(),
            })
        }
    }

    /// Begins to read a window. [`Uia::go_on`] does the work.
    pub(crate) fn begin(&self, window: HWND) -> Result<Walk> {
        // SAFETY: the handle may be invalid by now, which gives an error.
        let root = unsafe {
            self.automation
                .ElementFromHandleBuildCache(window, &self.level_request)
        }?;
        self.pulse.beat();
        Ok(Walk {
            whole: node(&root, None).bounds,
            is_complete: true,
            todo: vec![Todo {
                parent: None,
                element: root,
                is_known: false,
                page: None,
            }],
        })
    }

    /// Adds a window and what is visible in it. Returns `false` if the time was
    /// over, and the next call goes on from there.
    ///
    /// Asks level by level, and skips a part that is off the screen together
    /// with everything in it. A long page takes too long as a whole, because the
    /// app then goes through all of it. A small part that is completely on the
    /// screen is read with one question.
    pub(crate) fn go_on(
        &self,
        walk: &mut Walk,
        deadline: Instant,
        reading: &mut Reading,
    ) -> Result<bool> {
        let whole = walk.whole;
        let todo = &mut walk.todo;
        while !todo.is_empty() {
            if reading.nodes.len() >= MAX_NODES {
                walk.is_complete = false;
                todo.clear();
                break;
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            let Some(Todo {
                parent,
                element,
                is_known,
                page,
            }) = todo.pop()
            else {
                break;
            };
            let node = node(&element, parent);
            // SAFETY: reads from our copy. Not asked for in a part that is
            // known, because that has only what is on the screen.
            let is_off =
                !is_known && unsafe { element.CachedIsOffscreen() }.is_ok_and(|b| b.as_bool());
            // An empty box can still have something visible in it. So can one that
            // is as large as the page's view: many sites put everything in such
            // a box, and it moves off the screen when the page is scrolled.
            let is_empty = node.bounds.width == 0 || node.bounds.height == 0;
            let may_overflow =
                !node.is_text && (is_empty || page.is_some_and(|page| fills(node.bounds, page)));
            if is_off && !may_overflow && !node.state.focused {
                continue;
            }
            let page = if node.is_page {
                Some(node.bounds)
            } else {
                page
            };
            // SAFETY: reads from our copy.
            let kind = unsafe { element.CachedControlType() }.unwrap_or_default();
            let position = reading.nodes.len();
            let has_nothing_new = has_nothing_new_inside(kind, &node);
            let is_small = is_small_part(&node, whole);
            if node.state.focused {
                reading.focus_claims.push(position);
            }
            reading.nodes.push(node);
            reading.live.push(element.clone());
            // SAFETY: reads from our copy.
            if let Ok(process) = unsafe { element.CachedProcessId() }
                && !reading.processes.contains(&process)
            {
                reading.processes.push(process);
            }
            // SAFETY: reads from our copy.
            if let Ok(window) = unsafe { element.CachedNativeWindowHandle() }
                && !window.is_invalid()
            {
                reading.windows.push(window);
            }
            if has_nothing_new {
                continue;
            }
            let inside = if is_known {
                Ok(element.clone())
            } else {
                let request = if is_small {
                    &self.request
                } else {
                    &self.level_request
                };
                // SAFETY: the request is valid. An element that is gone gives
                // an error.
                unsafe { element.BuildUpdatedCache(request) }
            };
            let first_child = todo.len();
            match inside {
                // SAFETY: reads from our copy. No children gives an error.
                Ok(inside) => unsafe {
                    self.pulse.beat();
                    if let Ok(children) = inside.GetCachedChildren() {
                        for i in 0..children.Length()? {
                            todo.push(Todo {
                                parent: Some(position),
                                element: children.GetElement(i)?,
                                is_known: is_known || is_small,
                                page,
                            });
                        }
                    }
                },
                // The window itself does not answer, so nothing in it will.
                Err(error) if position == 0 => return Err(error),
                Err(_) => walk.is_complete = false,
            }
            // The last one is taken first, so turn them around.
            todo[first_child..].reverse();
        }
        // A page that shows nothing was not really read. Chrome also shares a
        // page only about a second after the first request.
        let nodes = &reading.nodes;
        let is_blank = |i: usize| {
            // What is inside an element follows it directly.
            let mut inside = nodes[i + 1..]
                .iter()
                .take_while(|n| n.parent.is_some_and(|p| p >= i));
            nodes[i].is_page && !inside.any(|n| !n.name.trim().is_empty())
        };
        walk.is_complete &= !(0..nodes.len()).any(is_blank);
        Ok(true)
    }

    /// Asks Windows which element really has the focus, and corrects the rest.
    /// If that stays unknown, nothing has the focus and the gate asks the user.
    ///
    /// Gives `false` if a page has the focus that was not read, as while a
    /// browser is loading it. Then the reading is not complete.
    pub(crate) fn settle_focus(&self, reading: &mut Reading, is_in_front: bool) -> bool {
        let real = is_in_front.then(|| self.focused()).and_then(Result::ok);
        let mut is_found = false;
        for &position in &reading.focus_claims {
            let is_real = real
                .as_ref()
                .is_some_and(|(real, _)| self.is_same(&reading.live[position], real));
            is_found |= is_real;
            let state = &mut reading.nodes[position].state;
            // A password field keeps its claim, so that typing is refused.
            state.focused = is_real || state.is_password;
        }
        if let Some((real, mut node)) = real.filter(|_| !is_found) {
            // SAFETY: reads from our copy.
            let process = unsafe { real.CachedProcessId() };
            // The user may just have switched to an app that is not allowed.
            if process.is_ok_and(|p| reading.processes.contains(&p)) {
                let is_page = node.is_page;
                node.state.focused = true;
                reading.nodes.push(node);
                reading.live.push(real);
                return !is_page;
            }
        }
        true
    }

    /// Reads the window and the element with the focus, and nothing else. Gives
    /// `false` if it is not clear what has the focus.
    pub(crate) fn read_focus(&self, target: &Target, reading: &mut Reading) -> Result<bool> {
        let Ok((focus, mut node)) = self.focused() else {
            return Ok(false);
        };
        // SAFETY: reads from our copy.
        let process = unsafe { focus.CachedProcessId() };
        // A page has the focus itself while something in it is about to get it.
        let is_clear = target.is_in_front
            && !node.is_page
            && process.is_ok_and(|p| u32::try_from(p) == Ok(target.process));
        if is_clear {
            node.state.focused = true;
            reading.nodes.push(node);
            reading.live.push(focus);
        }
        Ok(is_clear)
    }

    /// The element with the keyboard focus, in any app.
    pub(crate) fn focused(&self) -> Result<(IUIAutomationElement, Node)> {
        // SAFETY: the request is valid.
        let element = unsafe {
            self.automation
                .GetFocusedElementBuildCache(&self.one_request)
        }?;
        self.pulse.beat();
        let node = node(&element, None);
        Ok((element, node))
    }

    /// Asks the app again about one element.
    pub(crate) fn refresh(&self, element: &IUIAutomationElement) -> Result<Node> {
        // SAFETY: the request is valid. An element that is gone gives an error.
        let new = unsafe { element.BuildUpdatedCache(&self.one_request) }?;
        self.pulse.beat();
        Ok(node(&new, None))
    }

    /// Whether the app hides it from the user. Unknown means no.
    pub(crate) fn is_hidden(&self, element: &IUIAutomationElement) -> bool {
        // SAFETY: an element that is gone gives an error, and Windows accepts
        // any window handle.
        unsafe {
            // In older apps each control is a window, and a hidden one still
            // claims to be on the screen.
            element.CurrentIsOffscreen().is_ok_and(|b| b.as_bool())
                || element
                    .CurrentNativeWindowHandle()
                    .is_ok_and(|w| !w.is_invalid() && !IsWindowVisible(w).as_bool())
        }
    }

    /// The text in a field. Never call this for a password field.
    pub(crate) fn text(&self, element: &IUIAutomationElement) -> Option<PrivateText> {
        // SAFETY: Windows checks that the pattern has the right type. Both calls
        // give an error if the field has no text.
        let value = unsafe {
            element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|pattern| pattern.CurrentValue())
        };
        value
            .ok()
            .map(|text| PrivateText::new(String::from_utf16_lossy(&text)))
    }

    /// Whether a click at this point reaches the element or something in it.
    pub(crate) fn is_hit(&self, element: &IUIAutomationElement, point: POINT) -> Result<bool> {
        // SAFETY: the request is valid. Above the desktop there is no parent,
        // which gives an error.
        unsafe {
            let mut hit = self
                .automation
                .ElementFromPointBuildCache(point, &self.one_request)?;
            let walker = self.automation.RawViewWalker()?;
            for _ in 0..MAX_PARENTS {
                self.pulse.beat();
                if self.is_same(&hit, element) {
                    return Ok(true);
                }
                let Ok(parent) = walker.GetParentElementBuildCache(&hit, &self.one_request) else {
                    break;
                };
                hit = parent;
            }
        }
        Ok(false)
    }

    /// What is at this point: the innermost element, and everything around it.
    pub(crate) fn chain_at(&self, point: POINT) -> Result<Vec<Node>> {
        // SAFETY: as in `is_hit`.
        unsafe {
            let mut hit = self
                .automation
                .ElementFromPointBuildCache(point, &self.one_request)?;
            let walker = self.automation.RawViewWalker()?;
            let mut chain = vec![node(&hit, None)];
            while chain.len() < MAX_PARENTS {
                self.pulse.beat();
                let Ok(parent) = walker.GetParentElementBuildCache(&hit, &self.one_request) else {
                    break;
                };
                chain.push(node(&parent, None));
                hit = parent;
            }
            Ok(chain)
        }
    }

    pub(crate) fn is_same(&self, a: &IUIAutomationElement, b: &IUIAutomationElement) -> bool {
        // SAFETY: the identifier is part of the cache request. The arrays are
        // used only if the type says so, and live as long as `a` and `b` here.
        unsafe {
            let (Ok(a), Ok(b)) = (
                a.GetCachedPropertyValue(UIA_RuntimeIdPropertyId),
                b.GetCachedPropertyValue(UIA_RuntimeIdPropertyId),
            ) else {
                return false;
            };
            let (a, b) = (&a.Anonymous.Anonymous, &b.Anonymous.Anonymous);
            let is_list = |vt| vt == VT_ARRAY | VT_I4;
            is_list(a.vt)
                && is_list(b.vt)
                && self
                    .automation
                    .CompareRuntimeIds(a.Anonymous.parray, b.Anonymous.parray)
                    .is_ok_and(|same| same.as_bool())
        }
    }
}

/// Whether to skip what is inside. A button's parts only repeat its name.
fn has_nothing_new_inside(kind: UIA_CONTROLTYPE_ID, node: &Node) -> bool {
    let is_simple = matches!(
        node.role,
        Role::Link | Role::Button | Role::CheckBox | Role::RadioButton
    );
    let has_only_parts = [UIA_ImageControlTypeId, UIA_ScrollBarControlTypeId].contains(&kind);
    node.is_text
        || node.role == Role::Edit
        || has_only_parts
        || (is_simple && !node.name.is_empty())
}

/// Whether a box in a page is about as large as what the page shows at once.
fn fills(part: ScreenRect, page: ScreenRect) -> bool {
    let (height, view) = (u64::from(part.height), u64::from(page.height));
    part.width >= page.width / 2 && height * 10 >= view * 8 && height * 10 <= view * 12
}

/// Whether it is completely inside the window and much smaller, so that it
/// cannot hold a long page.
fn is_small_part(node: &Node, whole: ScreenRect) -> bool {
    let part = node.bounds;
    let end = |from: i32, size: u32| i64::from(from) + i64::from(size);
    let area = |r: ScreenRect| u64::from(r.width) * u64::from(r.height);
    !node.is_page
        && part.left >= whole.left
        && part.top >= whole.top
        && end(part.left, part.width) <= end(whole.left, whole.width)
        && end(part.top, part.height) <= end(whole.top, whole.height)
        && area(part) > 0
        && area(part) * 3 <= area(whole)
}

fn node(element: &IUIAutomationElement, parent: Option<usize>) -> Node {
    // SAFETY: every property below is part of the cache request, so these read
    // from our copy. A property that is missing gives an error.
    unsafe {
        let kind = element.CachedControlType().unwrap_or_default();
        // Without a default value, "does not apply" stays different from "no".
        let value = |property| element.GetCachedPropertyValueEx(property, true).ok();
        let yes_or_no = |property| bool::try_from(&value(property)?).ok();
        let is_read_only = yes_or_no(UIA_ValueIsReadOnlyPropertyId);
        let toggle = value(UIA_ToggleToggleStatePropertyId).and_then(|v| i32::try_from(&v).ok());
        Node {
            parent,
            role: role(kind, is_read_only),
            // A field that nobody can type in is only text.
            is_page: kind == UIA_DocumentControlTypeId && is_read_only != Some(false),
            is_text: kind == UIA_TextControlTypeId
                || (kind == UIA_EditControlTypeId && is_read_only != Some(false)),
            name: element
                .CachedName()
                .map(|name| String::from_utf16_lossy(&name))
                .unwrap_or_default(),
            bounds: element
                .CachedBoundingRectangle()
                .map(bounds)
                .unwrap_or(EMPTY),
            state: ElementState {
                enabled: element.CachedIsEnabled().is_ok_and(|b| b.as_bool()),
                focused: element.CachedHasKeyboardFocus().is_ok_and(|b| b.as_bool()),
                // Unknown counts as a password, so that typing is refused.
                is_password: element.CachedIsPassword().map_or(true, |b| b.as_bool()),
                on: match toggle.map(ToggleState) {
                    Some(state) if state == ToggleState_On => Some(true),
                    Some(state) if state == ToggleState_Off => Some(false),
                    Some(_) => None,
                    None => yes_or_no(UIA_SelectionItemIsSelectedPropertyId),
                },
            },
        }
    }
}

const EMPTY: ScreenRect = ScreenRect {
    left: 0,
    top: 0,
    width: 0,
    height: 0,
};

fn bounds(r: RECT) -> ScreenRect {
    let size = |from: i32, to: i32| u32::try_from(i64::from(to) - i64::from(from)).unwrap_or(0);
    ScreenRect {
        left: r.left,
        top: r.top,
        width: size(r.left, r.right),
        height: size(r.top, r.bottom),
    }
}

fn role(kind: UIA_CONTROLTYPE_ID, is_read_only: Option<bool>) -> Role {
    #[allow(non_upper_case_globals, reason = "names from Windows")]
    match kind {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => Role::Button,
        UIA_CheckBoxControlTypeId => Role::CheckBox,
        UIA_ComboBoxControlTypeId => Role::ComboBox,
        // A web page is a read-only document. Letters there are shortcuts.
        UIA_DocumentControlTypeId if is_read_only == Some(false) => Role::Document,
        UIA_EditControlTypeId if is_read_only == Some(false) => Role::Edit,
        UIA_HyperlinkControlTypeId => Role::Link,
        UIA_ListItemControlTypeId | UIA_DataItemControlTypeId => Role::ListItem,
        UIA_MenuItemControlTypeId => Role::MenuItem,
        UIA_RadioButtonControlTypeId => Role::RadioButton,
        UIA_TabItemControlTypeId => Role::Tab,
        UIA_TreeItemControlTypeId => Role::TreeItem,
        _ => Role::Other,
    }
}
