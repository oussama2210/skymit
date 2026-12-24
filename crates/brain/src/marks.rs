//! Notes that the AI draws on the screen, in words like those of a step.

use skymitt_core::{Element, Mark, PrivateText, ScreenPoint, ScreenRect, UiSnapshot, View};

use crate::script::{BadStep, element_called, parse_point};

/// Enough for a lesson or a score, and too few to hide the screen.
const MOST_MARKS: usize = 40;
const LONGEST_TEXT: usize = 300;
/// Half the size of a circle around a place, in pixels of the picture.
const RADIUS: u32 = 24;

const HELP: &str = "use circle, box, arrow, text or clear";

/// Adds to `marks`, or takes them away after `clear`.
///
/// ```text
/// circle Save                          around something from the last look
/// circle #12                           the same by its number
/// circle 300,200 size 40               a place in the last picture
/// box 10,20 to 200,100                 also: box Save
/// arrow 400,300 to Save                from a place to a place or a thing
/// text 100,80 = First click here       also: text Save = ..., below the thing
/// clear
/// ```
pub fn draw<S: AsRef<str>>(
    lines: &[S],
    seen: Option<&UiSnapshot>,
    view: Option<&View>,
    marks: &mut Vec<Mark>,
) -> Result<(), BadStep> {
    let mut all = marks.clone();
    for line in lines {
        let line = line.as_ref().trim();
        if line.eq_ignore_ascii_case("clear") {
            all.clear();
            continue;
        }
        all.push(mark(line, seen, view).map_err(|why| BadStep::new(line, &why))?);
        if all.len() > MOST_MARKS {
            return Err(BadStep::new(
                line,
                "there are too many marks, so clear first",
            ));
        }
    }
    // Only now, so that a mistake changes nothing.
    *marks = all;
    Ok(())
}

/// A thing on the screen or a place in the picture.
enum Spot {
    Thing(ScreenRect),
    Place(ScreenPoint),
}

fn mark(line: &str, seen: Option<&UiSnapshot>, view: Option<&View>) -> Result<Mark, String> {
    let (verb, rest) = line.split_once(' ').ok_or(HELP)?;
    let rest = rest.trim();
    let point = |text: &str| on_screen(text, view);
    let spot = |text: &str| match point(text)? {
        Some(place) => Ok(Spot::Place(place)),
        None => thing(text, seen).map(Spot::Thing),
    };
    match verb.to_lowercase().as_str() {
        "circle" => {
            let (what, size) = match rest.rsplit_once(" size ") {
                Some((what, size)) if parse_point(what).is_some() => {
                    let size = size.trim().parse().ok().filter(|s| (4..=1000).contains(s));
                    (what, size.ok_or("size is a number from 4 to 1000")?)
                }
                _ => (rest, RADIUS),
            };
            Ok(Mark::Circle(match spot(what)? {
                Spot::Thing(area) => area,
                Spot::Place(middle) => around(middle, size, view),
            }))
        }
        "box" => match rest.split_once(" to ") {
            Some((from, to)) if parse_point(from).is_some() => {
                let (Some(from), Some(to)) = (point(from)?, point(to)?) else {
                    return Err("a box looks like this: box 10,20 to 200,100".to_owned());
                };
                Ok(Mark::Box(between(from, to)))
            }
            _ => thing(rest, seen).map(Mark::Box),
        },
        "arrow" => {
            let help = "an arrow looks like this: arrow 400,300 to Save";
            let (from, to) = rest.split_once(" to ").ok_or(help)?;
            let from = point(from)?.ok_or(help)?;
            let to = match spot(to)? {
                Spot::Place(place) => place,
                Spot::Thing(area) => edge(area, from),
            };
            Ok(Mark::Arrow { from, to })
        }
        "text" => {
            let help = "text looks like this: text 100,80 = First click here";
            let (place, text) = rest.split_once('=').ok_or(help)?;
            let text = text.trim().replace("\\n", "\n");
            if text.is_empty() || text.chars().count() > LONGEST_TEXT {
                return Err("a text has 1 to 300 letters".to_owned());
            }
            let at = match spot(place.trim())? {
                Spot::Place(place) => place,
                Spot::Thing(area) => ScreenPoint {
                    x: area.left,
                    y: area.top.saturating_add_unsigned(area.height + 14),
                },
            };
            let text = PrivateText::new(text);
            Ok(Mark::Text { at, text })
        }
        _ => Err(HELP.to_owned()),
    }
}

/// `Ok(None)` if this is no place but a name.
fn on_screen(text: &str, view: Option<&View>) -> Result<Option<ScreenPoint>, String> {
    let Some((x, y)) = parse_point(text) else {
        return Ok(None);
    };
    let view = view.ok_or("take a picture with see first")?;
    match view.on_screen(x, y) {
        Some(place) => Ok(Some(place)),
        None => Err(format!("{x},{y} is outside of the picture")),
    }
}

fn thing(name: &str, seen: Option<&UiSnapshot>) -> Result<ScreenRect, String> {
    let seen = seen.ok_or("call look or see first")?;
    let is_it = |id| move |e: &&Element| e.id == id;
    let id = element_called(seen, name)?;
    let element = seen.elements.iter().find(is_it(id));
    Ok(element.ok_or("it is gone")?.bounds)
}

fn around(middle: ScreenPoint, size: u32, view: Option<&View>) -> ScreenRect {
    // The picture may be smaller than the screen.
    let real = view.map_or(size, |view| {
        (u64::from(size) * u64::from(view.area.width) / u64::from(view.width.max(1))) as u32
    });
    ScreenRect {
        left: middle.x.saturating_sub_unsigned(real),
        top: middle.y.saturating_sub_unsigned(real),
        width: 2 * real,
        height: 2 * real,
    }
}

pub(crate) fn between(a: ScreenPoint, b: ScreenPoint) -> ScreenRect {
    ScreenRect {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        width: a.x.abs_diff(b.x),
        height: a.y.abs_diff(b.y),
    }
}

/// Where a line from this place to the middle of the thing meets its edge, so
/// that the arrow does not hide the thing.
fn edge(area: ScreenRect, from: ScreenPoint) -> ScreenPoint {
    const AIR: f64 = 6.0;
    let half = (
        f64::from(area.width) / 2.0 + AIR,
        f64::from(area.height) / 2.0 + AIR,
    );
    let middle = (
        f64::from(area.left) + half.0 - AIR,
        f64::from(area.top) + half.1 - AIR,
    );
    let (dx, dy) = (f64::from(from.x) - middle.0, f64::from(from.y) - middle.1);
    let part = (half.0 / dx.abs().max(0.001)).min(half.1 / dy.abs().max(0.001));
    let part = part.min(1.0);
    ScreenPoint {
        x: (middle.0 + dx * part).round() as i32,
        y: (middle.1 + dy * part).round() as i32,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use skymitt_core::{AppId, ElementId, ElementState, Integrity, Role, SnapshotId, WindowInfo};

    use super::*;

    fn screen() -> (UiSnapshot, View) {
        let app = AppId::new("a.exe");
        let area = ScreenRect {
            left: 100,
            top: 50,
            width: 80,
            height: 20,
        };
        let state = ElementState {
            enabled: true,
            focused: false,
            is_password: false,
            on: None,
        };
        let seen = UiSnapshot {
            id: SnapshotId(1),
            taken_at: Instant::now(),
            window: WindowInfo {
                app: app.clone(),
                title: PrivateText::new("A"),
                integrity: Integrity::Normal,
            },
            elements: vec![Element {
                id: ElementId(1),
                role: Role::Button,
                name: PrivateText::new("Save"),
                bounds: area,
                state,
            }],
            truncated: false,
        };
        let view = View {
            app,
            area: ScreenRect {
                left: -200,
                top: 0,
                width: 1000,
                height: 600,
            },
            width: 500,
            height: 300,
        };
        (seen, view)
    }

    fn drawn(lines: &[&str]) -> Result<Vec<Mark>, BadStep> {
        let (seen, view) = screen();
        let mut marks = Vec::new();
        draw(lines, Some(&seen), Some(&view), &mut marks).map(|()| marks)
    }

    #[test]
    fn marks_go_to_things_and_places() {
        let save = screen().0.elements[0].bounds;
        let marks = drawn(&[
            "circle Save",
            "box #1",
            "circle 100,50 size 10",
            "box 10,10 to 5,20",
            "text save = Click\\nhere",
            "arrow 150,200 to Save",
        ])
        .expect("marks");
        assert_eq!(marks[0], Mark::Circle(save));
        assert_eq!(marks[1], Mark::Box(save));
        // The picture is half as large as the screen and starts at -200.
        let circle = ScreenRect {
            left: 1 - 20,
            top: 101 - 20,
            width: 40,
            height: 40,
        };
        assert_eq!(marks[2], Mark::Circle(circle));
        let square = ScreenRect {
            left: -189,
            top: 21,
            width: 10,
            height: 20,
        };
        assert_eq!(marks[3], Mark::Box(square));
        let Mark::Text { at, text } = &marks[4] else {
            panic!("a text");
        };
        assert_eq!((at.x, at.y, text.expose()), (100, 84, "Click\nhere"));
        let Mark::Arrow { to, .. } = &marks[5] else {
            panic!("an arrow");
        };
        assert!(to.y > 70 && to.y < 80, "it ends just below the button");
    }

    #[test]
    fn a_mistake_changes_nothing_and_clear_removes_all() {
        for wrong in [
            "circle Nothing",
            "circle 900,10",
            "text Save =",
            "arrow Save to 1,1",
            "wave Save",
            "circle",
        ] {
            assert!(drawn(&["box Save", wrong]).is_err(), "{wrong}");
        }
        let marks = drawn(&["box Save", "clear", "circle Save"]).expect("marks");
        assert_eq!(marks.len(), 1);
        assert!(drawn(&["box Save"; 41]).is_err());
        let mut marks = Vec::new();
        assert!(draw(&["circle 1,1"], None, None, &mut marks).is_err());
    }
}
