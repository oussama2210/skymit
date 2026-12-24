//! Scrolls until something can be seen. Needs no model for each scroll.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use skymitt_core::{Action, Direction, Element, Role, ScreenRect, UiSnapshot};

type View = Vec<(String, ScreenRect)>;

/// How far one notch of the wheel moves a page, as in Chrome. Other apps move
/// less.
const NOTCH: i64 = 100;
/// A page can take a moment to move or to load more, so one look that shows
/// nothing new does not prove that this is the end.
const SAME_VIEWS: u32 = 3;
/// A slow page reports only after a moment that it moved. Scrolling again before
/// that would skip a part of it.
const SCROLL_TIME: Duration = Duration::from_millis(800);
/// How long to wait for a window that keeps changing, in looks. Some never
/// stand still, such as a page with a video.
const MOVING_LOOKS: u32 = 5;
/// How often to look again when only a part of the window could be read. A page
/// can need several seconds to load.
const PARTIAL_LOOKS: u32 = 30;

/// What to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seeking {
    Found,
    Scroll(Action),
    /// Only a part of the window could be read, so scrolling on could miss it,
    /// or it may still move.
    LookAgain,
    /// The view no longer moves, and it is not here.
    End,
    /// The window cannot be read well enough to know.
    Unsure,
}

/// Looks for a text by scrolling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seek {
    wanted: String,
    direction: Direction,
    /// Links and buttons that had the text before the first scroll, such as in
    /// a table of contents. The user means the place, not the link to it.
    links_before: Option<HashSet<String>>,
    /// The last look, also while the window was moving.
    last_view: View,
    /// The last view that stood still.
    last_still: View,
    same_views: u32,
    scrolled_at: Option<Instant>,
    partial_looks: u32,
    moving_looks: u32,
}

impl Seek {
    pub fn new(wanted: &str, direction: Direction) -> Self {
        Self {
            wanted: wanted.trim().to_lowercase(),
            direction,
            links_before: None,
            last_view: Vec::new(),
            last_still: Vec::new(),
            same_views: 0,
            scrolled_at: None,
            partial_looks: 0,
            moving_looks: 0,
        }
    }

    pub fn next(&mut self, seen: &UiSnapshot) -> Seeking {
        let name = |e: &Element| e.name.expose().trim().to_lowercase();
        let view: Vec<_> = seen.elements.iter().map(|e| (name(e), e.bounds)).collect();
        let is_still = view == self.last_view && !view.is_empty();
        self.last_view = view;
        // A page moves smoothly, and while it loads, links appear without any
        // scrolling. Judging too early would skip a part of it.
        if !is_still && self.moving_looks < MOVING_LOOKS {
            self.moving_looks += 1;
            return Seeking::LookAgain;
        }
        self.moving_looks = 0;

        let title = seen.window.title.expose().to_lowercase();
        let has_it = |name: &str| name.contains(&self.wanted);
        // The page itself is named like its title, wherever we are in it.
        let is_text = |e: &&Element| e.role == Role::Other && !title.contains(&name(e));
        let mut texts = seen.elements.iter().filter(is_text);
        if texts.any(|e| has_it(&name(e))) {
            return Seeking::Found;
        }
        let links: HashSet<String> = seen
            .elements
            .iter()
            .filter(|e| e.role != Role::Other)
            .map(name)
            .filter(|name| has_it(name))
            .collect();

        // What was left out may be what we look for, or what moved.
        if seen.truncated {
            self.partial_looks += 1;
            return if self.partial_looks > PARTIAL_LOOKS {
                Seeking::Unsure
            } else {
                Seeking::LookAgain
            };
        }
        self.partial_looks = 0;

        let before = self.links_before.get_or_insert_with(|| links.clone());
        if links.iter().any(|link| !before.contains(link)) {
            return Seeking::Found;
        }

        if self.last_still == self.last_view {
            let waited = |at: Instant| seen.taken_at.saturating_duration_since(at);
            if self.scrolled_at.is_some_and(|at| waited(at) < SCROLL_TIME) {
                return Seeking::LookAgain;
            }
            self.same_views += 1;
        } else {
            self.same_views = 0;
            self.last_still.clone_from(&self.last_view);
        }
        if self.same_views >= SAME_VIEWS {
            return Seeking::End;
        }
        self.scrolled_at = Some(seen.taken_at);
        Seeking::Scroll(Action::Scroll {
            at: None,
            direction: self.direction,
            steps: notches(seen),
        })
    }
}

/// About two thirds of what the window shows, so that nothing is skipped.
fn notches(seen: &UiSnapshot) -> u8 {
    let bounds = || seen.elements.iter().map(|e| e.bounds);
    let top = bounds().map(|b| i64::from(b.top)).min();
    let bottom = bounds()
        .map(|b| i64::from(b.top) + i64::from(b.height))
        .max();
    let height = bottom.zip(top).map_or(0, |(bottom, top)| bottom - top);
    // An element can be much taller than the window, so there is a limit.
    (height * 2 / 3 / NOTCH).clamp(2, 5) as u8
}
