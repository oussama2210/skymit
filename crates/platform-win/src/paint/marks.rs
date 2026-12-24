//! Circles, arrows and notes that show the user something on the screen.

use skymitt_core::{Mark, ScreenPoint, ScreenRect};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS;
use windows::core::Result;
use windows_numerics::Vector2;

use super::{Canvas, INK, Painter, Rgb, WHITE, at};

/// White around the colour, so that a line can be seen on every background.
const EDGE: f32 = 7.0;
const LINE: f32 = 4.0;
/// Space between a thing and the line around it.
const AIR: f32 = 6.0;
const HEAD: f32 = 16.0;
const TEXT: f32 = 16.0;
const TEXT_WIDTH: f32 = 340.0;
const PADDING: f32 = 10.0;

impl Painter {
    /// Draws all marks that are on this display.
    pub(crate) fn marks(
        &self,
        canvas: &mut Canvas,
        marks: &[Mark],
        display: ScreenRect,
        scale: f32,
    ) -> Result<()> {
        let (width, height) = (display.width as i32, display.height as i32);
        canvas.grow(width, height)?;
        self.frame(canvas, 0, width, height, || {
            let here = |p: ScreenPoint| at((p.x - display.left) as f32, (p.y - display.top) as f32);
            // Words last, so that no line hides them.
            for mark in marks {
                match mark {
                    Mark::Circle(area) => self.ring(*area, display, scale, true)?,
                    Mark::Box(area) => self.ring(*area, display, scale, false)?,
                    Mark::Arrow { from, to } => self.arrow(here(*from), here(*to), scale)?,
                    Mark::Text { .. } => {}
                }
            }
            for mark in marks {
                if let Mark::Text { at, text } = mark {
                    let size = at_size(width, height);
                    self.note(here(*at), text.expose(), size, scale)?;
                }
            }
            Ok(())
        })
    }

    fn ring(
        &self,
        area: ScreenRect,
        display: ScreenRect,
        scale: f32,
        is_round: bool,
    ) -> Result<()> {
        let air = AIR * scale;
        let left = (area.left - display.left) as f32 - air;
        let top = (area.top - display.top) as f32 - air;
        let width = area.width as f32 + 2.0 * air;
        let height = area.height as f32 + 2.0 * air;
        for (colour, line) in self.line_colours() {
            let brush = self.brush(colour, 1.0)?;
            // SAFETY: between BeginDraw and EndDraw, with a brush of this target.
            unsafe {
                if is_round {
                    let ellipse = D2D1_ELLIPSE {
                        point: at(left + width / 2.0, top + height / 2.0),
                        // An ellipse through the corners would be much larger.
                        radiusX: width / 2.0 + air,
                        radiusY: height / 2.0 + air,
                    };
                    self.target
                        .DrawEllipse(&ellipse, &brush, line * scale, &self.round);
                } else {
                    let rect = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left,
                            top,
                            right: left + width,
                            bottom: top + height,
                        },
                        radiusX: air,
                        radiusY: air,
                    };
                    self.target
                        .DrawRoundedRectangle(&rect, &brush, line * scale, &self.round);
                }
            }
        }
        Ok(())
    }

    fn arrow(&self, from: Vector2, to: Vector2, scale: f32) -> Result<()> {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let length = dx.hypot(dy).max(0.001);
        let (dx, dy) = (dx / length * HEAD * scale, dy / length * HEAD * scale);
        // Two short lines that lean 35 degrees to each side.
        let (sin, cos) = 35_f32.to_radians().sin_cos();
        let side = |sin: f32| at(to.x - dx * cos + dy * sin, to.y - dy * cos - dx * sin);
        for (colour, line) in self.line_colours() {
            let brush = self.brush(colour, 1.0)?;
            for (start, end) in [(from, to), (side(sin), to), (side(-sin), to)] {
                // SAFETY: as in `ring`.
                unsafe {
                    self.target
                        .DrawLine(start, end, &brush, line * scale, &self.round);
                }
            }
        }
        Ok(())
    }

    /// Words on a white card with a coloured edge. It stays on the display.
    fn note(&self, place: Vector2, text: &str, display: Vector2, scale: f32) -> Result<()> {
        let layout = self.paragraph(text, TEXT * scale, TEXT_WIDTH * scale)?;
        let mut size = DWRITE_TEXT_METRICS::default();
        // SAFETY: `size` is valid for writing.
        unsafe { layout.GetMetrics(&mut size) }?;
        let padding = PADDING * scale;
        let half = at(size.width / 2.0 + padding, size.height / 2.0 + padding);
        let stay = |at: f32, half: f32, end: f32| (at + half).min(end - half).max(half);
        let middle = at(
            stay(place.x, half.x, display.x),
            stay(place.y, half.y, display.y),
        );
        let corner = 9.0 * scale;
        for (grow, colour) in [(3.5, WHITE), (2.0, self.colour), (0.0, WHITE)] {
            let grow = grow * scale;
            self.block(
                middle,
                half.x + grow,
                half.y + grow,
                corner + grow,
                colour,
                1.0,
            )?;
        }
        let start = at(middle.x - half.x + padding, middle.y - half.y + padding);
        let width = size.width + 2.0;
        self.part(&layout, start, (0.0, size.height + 2.0), width, INK)
    }

    fn line_colours(&self) -> [(Rgb, f32); 2] {
        [(WHITE, EDGE), (self.colour, LINE)]
    }
}

fn at_size(width: i32, height: i32) -> Vector2 {
    at(width as f32, height as f32)
}

#[cfg(test)]
mod tests {
    use skymitt_core::PrivateText;

    use super::super::tests::Sheet;
    use super::super::{Canvas, Colour, Painter};
    use super::*;

    const DISPLAY: ScreenRect = ScreenRect {
        left: -200,
        top: 0,
        width: 700,
        height: 420,
    };

    fn point(x: i32, y: i32) -> ScreenPoint {
        ScreenPoint { x, y }
    }

    fn draw(marks: &[Mark]) -> Vec<[u8; 4]> {
        let painter = Painter::new(Colour::Sky, false).expect("Direct2D");
        let mut canvas = Canvas::new(1, 1).expect("memory");
        painter
            .marks(&mut canvas, marks, DISPLAY, 1.0)
            .expect("a picture");
        canvas.pixels(700, 420)
    }

    fn some_marks() -> Vec<Mark> {
        let button = ScreenRect {
            left: -140,
            top: 60,
            width: 110,
            height: 34,
        };
        vec![
            Mark::Circle(button),
            Mark::Box(ScreenRect {
                left: 140,
                ..button
            }),
            Mark::Arrow {
                from: point(20, 240),
                to: point(-60, 115),
            },
            Mark::Text {
                at: point(-20, 240),
                text: PrivateText::new("Click here first.\nThen choose the size that you want."),
            },
        ]
    }

    #[test]
    fn a_mark_leaves_its_middle_free() {
        let pixels = draw(&some_marks());
        let pixel = |x: i32, y: i32| pixels[(y * 700 + x + 200) as usize];
        assert_eq!(pixel(-85, 77), [0; 4], "the circled button can be seen");
        assert_eq!(pixel(195, 77), [0; 4], "and so can the one in the box");
        assert_ne!(pixel(195, 54), [0; 4], "the edge of the box");
        assert!(draw(&[]).iter().all(|pixel| *pixel == [0; 4]));
    }

    #[test]
    fn a_note_stays_on_the_display() {
        let note = |x, y| {
            draw(&[Mark::Text {
                at: point(x, y),
                text: PrivateText::new("A note at the edge"),
            }])
        };
        let count = |pixels: Vec<[u8; 4]>| pixels.iter().filter(|p| p[3] > 0).count();
        let whole = count(note(0, 100));
        for (x, y) in [(480, 400), (-200, 0), (9_000, 9_000)] {
            assert!(count(note(x, y)) * 10 > whole * 9, "{x},{y}");
        }
    }

    /// Set SKYMITT_MARKS to a file name to look at them.
    #[test]
    fn pictures_of_the_marks_for_a_person_to_check() {
        let Ok(file) = std::env::var("SKYMITT_MARKS") else {
            return;
        };
        let mut sheet = Sheet::new(700, 420);
        sheet.put(&draw(&some_marks()), 700, 0, 0);
        sheet.save(&file);
    }
}
