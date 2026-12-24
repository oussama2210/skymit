use std::time::Duration;

use crate::{
    ChatLink, ElementId, InstalledApp, PrivateText, ScreenPoint, ScreenRect, SnapshotId, WebAddress,
};

/// Something the agent can do to the computer.
///
/// Holds only what we can perform. When adding a variant, the compiler points to
/// the safety rule in `floor.rs` that must be written for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    ClickElement {
        id: ElementId,
        click: Click,
    },
    /// Replaces the whole value of an element.
    SetText {
        id: ElementId,
        text: PrivateText,
    },
    /// Types into whatever has the focus.
    TypeText {
        text: PrivateText,
    },
    /// Presses one key, with or without modifiers.
    Press(KeyCombo),
    /// Puts the mouse over an element without clicking, such as to open a menu.
    Hover {
        id: ElementId,
    },
    /// Holds the mouse button on one element and lets go on another.
    Drag {
        id: ElementId,
        onto: ElementId,
    },
    /// Clicks a place in a picture of the window, such as in a game or a map.
    ClickAt {
        spot: Spot,
        click: Click,
    },
    /// Puts the mouse on a place without clicking.
    HoverAt {
        point: ScreenPoint,
    },
    /// Holds the mouse button along a path, to draw a line or to drag something.
    Stroke {
        path: Vec<ScreenPoint>,
        button: Button,
        /// What the AI says is at the end.
        label: Option<PrivateText>,
    },
    /// Holds keys, holds the mouse button and turns the view, one beat after
    /// another, without waiting for the AI in between.
    Play(Play),
    /// Looks at a part of the screen all the time and answers what happens
    /// there within some milliseconds. An AI alone would need seconds.
    React {
        area: ScreenRect,
        when: Sight,
        reply: Play,
        time: Duration,
        /// Whether to end after the first reply.
        once: bool,
    },
    /// Turns the mouse wheel over an element, or over the middle of the window.
    Scroll {
        at: Option<ElementId>,
        direction: Direction,
        /// Notches of the wheel, from 1 to 20.
        steps: u8,
    },
    /// Runs JavaScript inside the program in front, if that program has a way of
    /// its own for this, such as Photoshop.
    RunScript(PrivateText),
    /// Needs no window, so it can be the first step of a task.
    Open(Open),
}

/// A place in a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub point: ScreenPoint,
    /// What the AI says is there. It can only make a rule stricter.
    pub label: Option<PrivateText>,
}

impl From<ScreenPoint> for Spot {
    fn from(point: ScreenPoint) -> Self {
        Self { point, label: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    /// Where the mouse button is pressed. Without it, only a game that has
    /// taken the pointer gets the button.
    pub at: Option<Spot>,
    pub beats: Vec<Beat>,
}

impl Play {
    pub fn uses_keys(&self) -> bool {
        self.beats
            .iter()
            .any(|beat| !beat.keys.is_empty() || beat.modifiers != Modifiers::default())
    }

    pub fn uses_mouse(&self) -> bool {
        self.beats.iter().any(|beat| beat.button.is_some())
    }
}

/// What is held together, and for how long. Nothing at all is a pause.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Beat {
    pub modifiers: Modifiers,
    pub keys: Vec<Key>,
    pub button: Option<Button>,
    /// How far the mouse moves to the right and down, such as to turn the view.
    pub turn: (i32, i32),
    pub time: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// Something that a simple comparison of pixels can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    /// The area looks different from the last time.
    Changes,
    /// Some of it has about this colour: red, green, blue.
    Shows([u8; 3]),
    /// None of it has about this colour.
    Loses([u8; 3]),
    /// Something is in it that does not look like the rest of it. An empty part
    /// has one colour, whatever colour that is.
    Fills,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// Something for Windows to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// Brings the app in front if it is open already.
    App(InstalledApp),
    /// Opens in the browser that the user has chosen in Windows.
    Web(WebAddress),
    /// Opens a new chat of an AI program that is not running yet.
    Chat(InstalledApp, ChatLink),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Single,
    Double,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyCombo {
    pub modifiers: Modifiers,
    pub key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Escape,
    Space,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    Function(u8),
    /// Media keys work in whichever app plays, also one in the background.
    PlayPause,
    NextTrack,
    PreviousTrack,
    StopMedia,
    VolumeUp,
    VolumeDown,
    Mute,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            // A character is typed text, so it must not reach a log.
            Key::Char(_) => "Char([private])",
            Key::Enter => "Enter",
            Key::Tab => "Tab",
            Key::Escape => "Escape",
            Key::Space => "Space",
            Key::Backspace => "Backspace",
            Key::Delete => "Delete",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Up => "Up",
            Key::Down => "Down",
            Key::Left => "Left",
            Key::Right => "Right",
            Key::Function(_) => "Function",
            Key::PlayPause => "PlayPause",
            Key::NextTrack => "NextTrack",
            Key::PreviousTrack => "PreviousTrack",
            Key::StopMedia => "StopMedia",
            Key::VolumeUp => "VolumeUp",
            Key::VolumeDown => "VolumeDown",
            Key::Mute => "Mute",
        })
    }
}

/// What the model asked for. It carries no permission of any kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// The snapshot the model was looking at.
    pub snapshot: SnapshotId,
    pub action: Action,
}
