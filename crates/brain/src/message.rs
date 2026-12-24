//! Brings one sentence of the user into the message box of an AI program.

use std::time::Duration;

use skymitt_core::{
    Action, Click, Element, Expected, Key, KeyCombo, Modifiers, Open, Outcome, PrivateText, Role,
    ScreenRect, UiSnapshot,
};

use crate::agent::{Happened, Next, Planner, Step};

/// An app that just started needs some time to show its message box.
const START_LIMIT: Duration = Duration::from_secs(20);
/// Looks to wait for the cursor before clicking into the box.
const LOOKS: u32 = 3;
/// An app that is still starting throws away what is typed, so its window must
/// look the same this many times first. That takes about two seconds.
const STILL_LOOKS: u32 = 6;
/// Longer messages may be shown in parts.
const SHOWN_LETTERS: usize = 40;

/// Signs that mean a command, not a sentence, at the start of a message.
const COMMAND_SIGNS: [char; 5] = ['/', '!', '#', '@', '$'];

/// Types the words and presses Enter, in the window that is in front.
#[derive(Debug)]
pub struct Message {
    open: Option<Open>,
    words: PrivateText,
    state: State,
    looks: u32,
    has_clicked: bool,
    /// The step under way is the click, not the typing.
    is_clicking: bool,
    /// The app is just starting.
    must_settle: bool,
    /// The box, how many elements there were, and how often it was the same.
    still: Option<(ScreenRect, usize, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Opening,
    Writing,
    Sending,
    /// Enter was pressed, but the box is gone or cannot be read.
    Looking,
    Sent,
    Failed(&'static str),
}

impl Message {
    /// `open` is what has to come in front first.
    pub fn new(words: &str, open: Option<Open>) -> Self {
        let words: String = words
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let words = words
            .trim_start_matches(|c: char| c.is_whitespace() || COMMAND_SIGNS.contains(&c))
            .trim_end();
        Self {
            state: if open.is_some() {
                State::Opening
            } else {
                State::Writing
            },
            must_settle: matches!(open, Some(Open::Chat(..))),
            open,
            words: PrivateText::new(words),
            looks: 0,
            has_clicked: false,
            is_clicking: false,
            still: None,
        }
    }

    fn write(&mut self, seen: Option<&UiSnapshot>) -> Next {
        let missing = "I found no message box. Click into it, then say it again";
        let wait = Next::WaitUpTo(START_LIMIT, missing.to_owned());
        let Some(seen) = seen else { return wait };
        if let Some(field) = seen.focused().filter(|e| is_box(e)) {
            if self.must_settle && !self.is_still(field, seen.elements.len()) {
                return wait;
            }
            self.is_clicking = false;
            return act(Action::TypeText {
                text: self.words.clone(),
            });
        }
        self.looks += 1;
        let field = only_box(seen);
        let is_ready = field
            .is_some_and(|field| !self.must_settle || self.is_still(field, seen.elements.len()));
        match field.map(|field| field.id) {
            Some(id) if is_ready && self.looks >= LOOKS && !self.has_clicked => {
                (self.has_clicked, self.is_clicking) = (true, true);
                act(Action::ClickElement {
                    id,
                    click: Click::Single,
                })
            }
            _ => wait,
        }
    }
}

impl Message {
    fn is_still(&mut self, field: &Element, count: usize) -> bool {
        let looks = match self.still {
            Some((bounds, before, looks)) if (bounds, before) == (field.bounds, count) => looks + 1,
            _ => 1,
        };
        self.still = Some((field.bounds, count, looks));
        looks >= STILL_LOOKS
    }

    /// Whether the chat shows the message.
    fn is_shown(&self, seen: &UiSnapshot) -> bool {
        let start: String = self.words.expose().chars().take(SHOWN_LETTERS).collect();
        let mut elements = seen.elements.iter().filter(|e| !is_box(e));
        elements.any(|e| e.name.expose().contains(&start))
    }
}

fn act(action: Action) -> Next {
    Next::Act(Step {
        action,
        expected: None,
    })
}

fn is_box(element: &Element) -> bool {
    matches!(element.role, Role::Edit | Role::Document) && !element.state.is_password
}

/// With several boxes, nobody knows which one is meant.
fn only_box(seen: &UiSnapshot) -> Option<&Element> {
    let mut boxes = seen.elements.iter().filter(|e| is_box(e));
    let first = boxes.next()?;
    boxes.next().is_none().then_some(first)
}

impl Planner for Message {
    fn next(&mut self, seen: Option<&UiSnapshot>) -> Next {
        if self.words.expose().is_empty() {
            return Next::GiveUp("there were no words".to_owned());
        }
        match (self.state, &self.open) {
            (State::Opening, Some(open)) => act(Action::Open(open.clone())),
            (State::Opening | State::Writing, _) => self.write(seen),
            // Enter in another place could do anything.
            (State::Sending, _) if !seen.and_then(UiSnapshot::focused).is_some_and(is_box) => {
                Next::LookAgain("the message box lost the cursor before I could send".to_owned())
            }
            (State::Sending, _) => Next::Act(Step {
                action: Action::Press(KeyCombo {
                    modifiers: Modifiers::default(),
                    key: Key::Enter,
                }),
                expected: Some(Expected::TargetLost(self.words.clone())),
            }),
            (State::Looking, _) if !seen.is_some_and(|seen| self.is_shown(seen)) => {
                Next::LookAgain("I pressed Enter, but I could not see that it was sent".to_owned())
            }
            (State::Looking, _) => Next::Done("Sent".to_owned()),
            (State::Sent, _) => Next::Done("Sent".to_owned()),
            (State::Failed(why), _) => Next::GiveUp(why.to_owned()),
        }
    }

    fn needs_only_focus(&self) -> bool {
        self.state == State::Sending
    }

    fn learn(&mut self, happened: &Happened) {
        self.state = match (happened, self.state) {
            (Happened::Performed(Outcome::Confirmed), State::Opening) => State::Writing,
            // Another window is in front, and the words are not meant for it.
            (Happened::Performed(_), State::Opening) => {
                State::Failed("The AI program did not come to the front")
            }
            (_, State::Writing) if self.is_clicking => State::Writing,
            (Happened::Performed(Outcome::Confirmed), State::Writing) => State::Sending,
            (Happened::Performed(_), State::Writing) => State::Failed(
                "I could not see your words in the message box, so I did not send them",
            ),
            (Happened::Performed(Outcome::Confirmed), _) => State::Sent,
            (Happened::Performed(Outcome::NotConfirmed), _) => State::Looking,
            (Happened::Performed(Outcome::Contradicted), _) => {
                State::Failed("Your words are still in the message box. They were not sent")
            }
            // Typing it again could send half of it twice.
            (Happened::Failed(slip), State::Writing | State::Sending) if slip.may_have_acted => {
                State::Failed("I could not finish typing. Your words may be half written")
            }
            (_, state) => state,
        };
    }
}
