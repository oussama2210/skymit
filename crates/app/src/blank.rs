//! Finds windows whose text says too little, such as a drawing program, a map or
//! a game. The AI then gets a picture without having to ask for one.

use skymitt_core::{Role, ScreenRect, UiSnapshot};

/// The window is divided into so many columns and rows.
const GRID: usize = 16;
/// An empty part of this size is more than a margin or a gap, in hundredths of
/// the window.
const LARGE: usize = 35;
/// Something larger than this is only the frame around other things.
const FRAME: usize = 25;
/// The title bar alone has some buttons.
const FEW: usize = 8;

/// Whether a large part of the window shows something that Windows has no
/// words for.
pub fn has_blank_part(seen: &UiSnapshot) -> bool {
    let named: Vec<_> = seen
        .elements
        .iter()
        .filter(|e| is_text_field(e.role) || !e.name.expose().trim().is_empty())
        .map(|e| e.bounds)
        .collect();
    if named.len() < FEW {
        return true;
    }
    let Some(window) = around(named.iter().copied()) else {
        return true;
    };
    let mut is_known = [[false; GRID]; GRID];
    for bounds in named {
        let size = u64::from(bounds.width) * u64::from(bounds.height) * 100;
        let whole = u64::from(window.width) * u64::from(window.height);
        // The name of a large text field says nothing about the text in it, such
        // as the code in an editor. A model without a picture made that up.
        if size > whole * FRAME as u64 {
            continue;
        }
        let columns = parts(bounds.left, bounds.width, window.left, window.width);
        for row in parts(bounds.top, bounds.height, window.top, window.height) {
            is_known[row][columns.clone()].fill(true);
        }
    }
    largest_gap(&is_known) * 100 >= LARGE * GRID * GRID
}

/// What a small one is for is known, even if it has no name.
fn is_text_field(role: Role) -> bool {
    matches!(role, Role::Edit | Role::Document)
}

fn around(all: impl Iterator<Item = ScreenRect>) -> Option<ScreenRect> {
    let end = |start: i32, size: u32| i64::from(start) + i64::from(size);
    let edges = |b: ScreenRect| (b.left, b.top, end(b.left, b.width), end(b.top, b.height));
    let (left, top, right, bottom) = all
        .filter(|b| b.width > 0 && b.height > 0)
        .map(edges)
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))?;
    Some(ScreenRect {
        left,
        top,
        width: u32::try_from(right - i64::from(left)).ok()?,
        height: u32::try_from(bottom - i64::from(top)).ok()?,
    })
}

/// The columns or rows that something touches.
fn parts(from: i32, length: u32, start: i32, whole: u32) -> std::ops::Range<usize> {
    let offset = i64::from(from) - i64::from(start);
    let (whole, grid) = (i64::from(whole.max(1)), GRID as i64);
    let limit = |at: i64| at.clamp(0, grid) as usize;
    let first = limit((offset * grid).div_euclid(whole));
    let last = limit(((offset + i64::from(length)) * grid + whole - 1).div_euclid(whole));
    first..last.max(first)
}

/// The size of the largest rectangle in which nothing is known.
fn largest_gap(is_known: &[[bool; GRID]; GRID]) -> usize {
    let mut largest = 0;
    let mut heights = [0; GRID];
    for row in is_known {
        for (height, known) in heights.iter_mut().zip(row) {
            *height = if *known { 0 } else { *height + 1 };
        }
        for first in 0..GRID {
            let mut lowest = GRID;
            for (last, height) in heights.iter().enumerate().skip(first) {
                lowest = lowest.min(*height);
                largest = largest.max(lowest * (last - first + 1));
            }
        }
    }
    largest
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use skymitt_core::{
        AppId, Element, ElementId, ElementState, Integrity, PrivateText, SnapshotId, WindowInfo,
    };

    use super::*;

    fn window(things: &[(Role, &str, [i32; 4])]) -> UiSnapshot {
        let element =
            |(at, (role, name, [left, top, width, height])): (usize, &(Role, &str, [i32; 4]))| {
                Element {
                    id: ElementId(at as u32),
                    role: *role,
                    name: PrivateText::new(*name),
                    bounds: ScreenRect {
                        left: *left,
                        top: *top,
                        width: *width as u32,
                        height: *height as u32,
                    },
                    state: ElementState {
                        enabled: true,
                        focused: false,
                        is_password: false,
                        on: None,
                    },
                }
            };
        UiSnapshot {
            id: SnapshotId(1),
            taken_at: Instant::now(),
            window: WindowInfo {
                app: AppId::new("test.exe"),
                title: PrivateText::new("Test"),
                integrity: Integrity::Normal,
            },
            elements: things.iter().enumerate().map(element).collect(),
            truncated: false,
        }
    }

    fn buttons() -> Vec<(Role, &'static str, [i32; 4])> {
        let mut all: Vec<_> = (0..10)
            .map(|i| (Role::Button, "Tool", [-1000 + i * 100, 0, 100, 60]))
            .collect();
        all.push((Role::Other, "Ready", [-1000, 780, 1000, 20]));
        all
    }

    #[test]
    fn a_canvas_needs_a_picture() {
        let mut things = buttons();
        assert!(has_blank_part(&window(&things)));
        // The name of the whole canvas says nothing about what is on it.
        things.push((Role::Other, "Canvas", [-1000, 60, 1000, 720]));
        assert!(has_blank_part(&window(&things)));
        assert!(has_blank_part(&window(&things[..3])), "a game");
        assert!(has_blank_part(&window(&[])));
    }

    #[test]
    fn text_that_cannot_be_read_needs_a_picture() {
        for role in [Role::Document, Role::Edit] {
            let mut things = buttons();
            things.push((role, "Editor content", [-1000, 60, 1000, 720]));
            assert!(has_blank_part(&window(&things)));
            for line in 0..12 {
                things.push((Role::Other, "Words", [-900, 60 + line * 60, 700, 30]));
            }
            assert!(!has_blank_part(&window(&things)), "its text is known");
        }
    }

    #[test]
    fn a_page_with_text_does_not() {
        let mut things = buttons();
        for field in 0..12 {
            things.push((Role::Edit, "", [-1000, 60 + field * 60, 1000, 40]));
        }
        assert!(!has_blank_part(&window(&things)), "a form");
        let mut things = buttons();
        for line in 0..12 {
            things.push((Role::Other, "Words", [-900, 60 + line * 60, 700, 30]));
        }
        assert!(!has_blank_part(&window(&things)), "text with a margin");
    }

    #[test]
    fn places_outside_do_no_harm() {
        assert_eq!(parts(-50, 20, 0, 100), 0..0);
        assert_eq!(parts(500, 20, 0, 100), GRID..GRID);
        assert_eq!(parts(-10, 200, 0, 100), 0..GRID);
        assert_eq!(parts(0, 0, 0, 0), 0..0);
        assert_eq!(largest_gap(&[[false; GRID]; GRID]), GRID * GRID);
        assert_eq!(largest_gap(&[[true; GRID]; GRID]), 0);
    }
}
