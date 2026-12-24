use std::time::Instant;

use crate::PrivateText;

/// Physical pixels on the virtual desktop. The origin can be negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    pub fn has(&self, point: ScreenPoint) -> bool {
        let is_in = |at: i32, start: i32, size: u32| {
            (0..i64::from(size)).contains(&(i64::from(at) - i64::from(start)))
        };
        is_in(point.x, self.left, self.width) && is_in(point.y, self.top, self.height)
    }

    /// The part of this that is inside of `other`. It can be empty.
    #[must_use]
    pub fn within(self, other: Self) -> Self {
        let both = |a: i32, a_size: u32, b: i32, b_size: u32| {
            let start = a.max(b);
            let end = (i64::from(a) + i64::from(a_size)).min(i64::from(b) + i64::from(b_size));
            let size = u32::try_from(end - i64::from(start)).unwrap_or(0);
            (start, size)
        };
        let (left, width) = both(self.left, self.width, other.left, other.width);
        let (top, height) = both(self.top, self.height, other.top, other.height);
        Self {
            left,
            top,
            width,
            height,
        }
    }
}

/// A physical pixel on the virtual desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenPoint {
    pub x: i32,
    pub y: i32,
}

/// Which part of the screen a picture shows, and how big the picture is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub app: AppId,
    pub area: ScreenRect,
    pub width: u32,
    pub height: u32,
}

impl View {
    /// Where a pixel of the picture is on the screen. `None` outside of it.
    pub fn on_screen(&self, x: u32, y: u32) -> Option<ScreenPoint> {
        if x >= self.width || y >= self.height {
            return None;
        }
        // The middle of the pixel, because the picture may be smaller.
        let place = |at: u32, size: u32, start: i32, real: u32| {
            let offset = (2 * u64::from(at) + 1) * u64::from(real) / (2 * u64::from(size));
            i32::try_from(i64::from(start) + i64::try_from(offset).ok()?).ok()
        };
        Some(ScreenPoint {
            x: place(x, self.width, self.area.left, self.area.width)?,
            y: place(y, self.height, self.area.top, self.area.height)?,
        })
    }
}

/// Something drawn on the screen to show the user something. Clicks go through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    Circle(ScreenRect),
    Box(ScreenRect),
    Arrow {
        from: ScreenPoint,
        to: ScreenPoint,
    },
    /// Starts here and may have several lines.
    Text {
        at: ScreenPoint,
        text: PrivateText,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SnapshotId(pub u64);

/// Valid only inside the snapshot that contains it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ElementId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Button,
    CheckBox,
    ComboBox,
    /// An editable multi-line text area, where Enter adds a line. A page that
    /// can only be read is [`Role::Other`].
    Document,
    /// A text field. Enter may submit it.
    Edit,
    Link,
    ListItem,
    MenuItem,
    RadioButton,
    Tab,
    TreeItem,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementState {
    pub enabled: bool,
    pub focused: bool,
    /// Set this to `true` when it cannot be read, so that typing is refused.
    pub is_password: bool,
    /// Whether a box, option or tab is on. `None` for everything else.
    pub on: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub id: ElementId,
    pub role: Role,
    /// Untrusted: the app, web page or email chose this text.
    pub name: PrivateText,
    pub bounds: ScreenRect,
    pub state: ElementState,
}

/// An app's program name, such as `notepad.exe`. Letter case is ignored.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppId(String);

impl AppId {
    pub fn new(program: &str) -> Self {
        Self(program.to_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integrity {
    /// Runs with the same rights as us, or fewer.
    Normal,
    Elevated,
    /// Could not be read. Treated as elevated.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub app: AppId,
    /// Untrusted, like element names.
    pub title: PrivateText,
    pub integrity: Integrity,
}

/// Which window to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// The window in front.
    Active,
    /// The topmost window of one app, even behind others.
    App(AppId),
}

/// The apps that the agent may read and use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Apps {
    Every,
    Only(Vec<AppId>),
}

impl Apps {
    pub fn has(&self, app: &AppId) -> bool {
        match self {
            Self::Every => true,
            Self::Only(apps) => apps.contains(app),
        }
    }

    pub fn add(&mut self, app: AppId) {
        match self {
            Self::Only(apps) if !apps.contains(&app) => apps.push(app),
            _ => {}
        }
    }
}

impl From<Vec<AppId>> for Apps {
    fn from(apps: Vec<AppId>) -> Self {
        Self::Only(apps)
    }
}

/// Reads what is on the screen.
pub trait UiTree {
    type Error;

    /// Must not read anything from an app that `allowed` does not have.
    fn snapshot(&self, scope: Scope, allowed: &Apps) -> Result<UiSnapshot, Self::Error>;
}

#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub id: SnapshotId,
    pub taken_at: Instant,
    pub window: WindowInfo,
    pub elements: Vec<Element>,
    /// A time or size limit was hit, so elements may be missing.
    pub truncated: bool,
}

impl UiSnapshot {
    /// What a click on this place reaches, as far as this snapshot knows. A
    /// password field always wins, and a button wins over the text in it.
    pub fn at(&self, point: ScreenPoint) -> Option<&Element> {
        let size = |e: &Element| u64::from(e.bounds.width) * u64::from(e.bounds.height);
        self.elements
            .iter()
            .filter(|e| e.bounds.has(point))
            .min_by_key(|e| (!e.state.is_password, e.role == Role::Other, size(e)))
    }

    /// Where typing goes. A password field wins if an app reports more than one
    /// focused element.
    pub fn focused(&self) -> Option<&Element> {
        self.elements
            .iter()
            .filter(|e| e.state.focused)
            .max_by_key(|e| e.state.is_password)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_never_leaves_its_window() {
        let rect = |left, top, width, height| ScreenRect {
            left,
            top,
            width,
            height,
        };
        let window = rect(-100, 0, 200, 100);
        assert_eq!(rect(-50, 10, 20, 20).within(window), rect(-50, 10, 20, 20));
        assert_eq!(
            rect(-150, 90, 100, 50).within(window),
            rect(-100, 90, 50, 10)
        );
        assert_eq!(rect(500, 10, 20, 20).within(window).width, 0);
        let huge = rect(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
        assert_eq!(huge.within(window), window);
    }
}
