//! Draws the box that opens when the agent speaks or asks for approval.

use skymitt_core::{Detail, Prompt};

use super::*;
use crate::answer::Spot;

const WIDTH: f32 = 400.0;
const PAD: f32 = 16.0;
/// Room for the shadow.
const EDGE: f32 = 14.0;
const HEADER: f32 = 52.0;
const ROW: f32 = 36.0;
const SPACE: f32 = 12.0;
const FOOTER: f32 = 16.0;
const INSET: f32 = 10.0;
const CORNER: f32 = 18.0;
/// More text than this goes on the next page.
const PAGE_LIMIT: f32 = 168.0;
/// The cloud in the box is this much smaller than the one in the dock.
pub(crate) const ICON: f32 = 0.42;

/// A box with everything measured. Has no `Debug`, because its text is private.
pub(crate) struct CardPlan {
    pub width: i32,
    pub height: i32,
    /// Left and top of the cloud's picture.
    pub icon: (i32, i32),
    spots: Vec<(Spot, [i32; 4])>,
    /// Where each page of the details starts and ends in the whole text.
    pages: Vec<(f32, f32)>,
    page_height: f32,
    title: IDWriteTextLayout,
    title_height: f32,
    details: Option<IDWriteTextLayout>,
}

impl CardPlan {
    pub(crate) fn pages(&self) -> usize {
        self.pages.len()
    }

    pub(crate) fn spot_at(&self, x: i32, y: i32) -> Option<Spot> {
        self.spots
            .iter()
            .find(|(_, [left, top, right, bottom])| {
                (*left..*right).contains(&x) && (*top..*bottom).contains(&y)
            })
            .map(|(spot, _)| *spot)
    }
}

/// What changes while the box is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CardView {
    pub page: usize,
    /// Whether a yes would count now.
    pub is_armed: bool,
    pub seconds_left: u64,
    pub hover: Option<Spot>,
}

struct Tones {
    back: Rgb,
    text: Rgb,
    quiet: Rgb,
    edge: (Rgb, f32),
}

impl Painter {
    fn tones(&self) -> Tones {
        if self.is_dark {
            Tones {
                back: [0.075, 0.115, 0.137],
                text: WHITE,
                quiet: [0.66, 0.73, 0.77],
                edge: (WHITE, 0.22),
            }
        } else {
            Tones {
                back: [0.985, 0.99, 1.0],
                text: [0.078, 0.141, 0.173],
                quiet: [0.35, 0.42, 0.46],
                edge: (INK, 0.14),
            }
        }
    }

    /// A box with a message, such as what the agent says.
    pub(crate) fn plan_message(&self, text: &str, scale: f32) -> Result<CardPlan> {
        let title = self.paragraph(text, 14.0 * scale, (WIDTH - 2.0 * PAD) * scale)?;
        let title_height = height_of(&title)?.min(PAGE_LIMIT * scale);
        let height = (HEADER + 2.0 * SPACE) * scale + title_height;
        let mut plan = plan(title, title_height, height, scale);
        plan.spots.push((Spot::Close, round_button(scale)));
        Ok(plan)
    }

    /// A box with a question, all that the user must know, and two buttons.
    pub(crate) fn plan_question(&self, prompt: &Prompt, scale: f32) -> Result<CardPlan> {
        let width = (WIDTH - 2.0 * PAD) * scale;
        let title = self.paragraph(prompt.question, 15.0 * scale, width)?;
        // SAFETY: the range may cover more than the text.
        unsafe { title.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range(0, u32::MAX)) }?;
        let title_height = height_of(&title)?;

        let details = self.rows(&prompt.details, width - 2.0 * INSET * scale, scale)?;
        let pages = split(&line_heights(&details)?, PAGE_LIMIT * scale);
        let page_height = pages.iter().map(|(a, b)| b - a).fold(0.0, f32::max);

        let buttons = (HEADER + 3.0 * SPACE + 2.0 * INSET) * scale + title_height + page_height;
        let height = buttons + (ROW + SPACE + FOOTER + SPACE) * scale;
        let mut plan = plan(title, title_height, height, scale);
        let half = (WIDTH - 2.0 * PAD - INSET) / 2.0;
        let top = EDGE * scale + buttons;
        for (spot, left) in [(Spot::No, PAD), (Spot::Yes, PAD + half + INSET)] {
            let left = (EDGE + left) * scale;
            let area = [left, top, left + half * scale, top + ROW * scale];
            plan.spots
                .push((spot, area.map(|side| side.round() as i32)));
        }
        plan.spots.push((Spot::Stop, round_button(scale)));
        plan.pages = pages;
        plan.page_height = page_height;
        plan.details = Some(details);
        Ok(plan)
    }

    /// Draws the whole box, except for the cloud.
    pub(crate) fn card(
        &self,
        canvas: &mut Canvas,
        plan: &CardPlan,
        prompt: Option<&Prompt>,
        view: CardView,
        scale: f32,
    ) -> Result<()> {
        canvas.grow(plan.width, plan.height)?;
        self.frame(canvas, 0, plan.width, plan.height, || {
            let tones = self.tones();
            let middle = at(plan.width as f32 / 2.0, plan.height as f32 / 2.0);
            let half = at(middle.x - EDGE * scale, middle.y - EDGE * scale);
            let corner = CORNER * scale;
            for i in (1..=5).rev() {
                let more = i as f32 * 2.2 * scale;
                let lower = at(middle.x, middle.y + 2.0 * scale);
                self.block(
                    lower,
                    half.x + more,
                    half.y + more,
                    corner + more,
                    INK,
                    0.035,
                )?;
            }
            let (edge, strength) = tones.edge;
            let line = 1.2 * scale;
            self.block(
                middle,
                half.x + line,
                half.y + line,
                corner + line,
                edge,
                strength,
            )?;
            self.block(middle, half.x, half.y, corner, tones.back, 0.98)?;

            let left = (EDGE + PAD) * scale;
            let top = EDGE * scale;
            let width = (WIDTH - 2.0 * PAD) * scale;
            let name = self.font(15.0 * scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let line = top + HEADER / 2.0 * scale;
            self.text(
                "Skymitt",
                &name,
                left + 42.0 * scale,
                line,
                width,
                tones.text,
            )?;
            let rule = at(middle.x, top + HEADER * scale);
            self.block(rule, width / 2.0, 0.5 * scale, 0.0, tones.quiet, 0.3)?;

            let start = at(left, top + (HEADER + SPACE) * scale);
            self.part(
                &plan.title,
                start,
                (0.0, plan.title_height),
                width,
                tones.text,
            )?;
            if let (Some(prompt), Some(details)) = (prompt, &plan.details) {
                let below = start.y + plan.title_height + SPACE * scale;
                self.details(plan, details, view.page, below, scale)?;
                self.footer(plan, prompt, view.seconds_left, scale)?;
            }
            for (spot, area) in &plan.spots {
                let is_last = view.page + 1 >= plan.pages();
                self.spot(*spot, *area, prompt, is_last, view, scale)?;
            }
            Ok(())
        })
    }

    /// The part of the question that may come from an app, on a panel of its
    /// own so that it does not look like our words.
    fn details(
        &self,
        plan: &CardPlan,
        details: &IDWriteTextLayout,
        page: usize,
        top: f32,
        scale: f32,
    ) -> Result<()> {
        let tones = self.tones();
        let half = plan.page_height / 2.0 + INSET * scale;
        let middle = at(plan.width as f32 / 2.0, top + half);
        let width = (WIDTH - 2.0 * PAD) * scale;
        self.block(middle, width / 2.0, half, INSET * scale, tones.quiet, 0.13)?;
        let start = at((EDGE + PAD + INSET) * scale, top + INSET * scale);
        let shown = plan.pages.get(page).copied().unwrap_or_default();
        self.part(
            details,
            start,
            shown,
            width - 2.0 * INSET * scale,
            tones.text,
        )
    }

    fn footer(&self, plan: &CardPlan, prompt: &Prompt, seconds: u64, scale: f32) -> Result<()> {
        let quiet = self.tones().quiet;
        let font = self.font(12.0 * scale, DWRITE_FONT_WEIGHT_NORMAL)?;
        let middle = plan.height as f32 - (EDGE + SPACE + FOOTER / 2.0) * scale;
        let left = (EDGE + PAD) * scale;
        self.text(prompt.hint, &font, left, middle, WIDTH * scale, quiet)?;
        let time = format!("{seconds} s");
        let width = self.width(&time, &font)?;
        let left = plan.width as f32 - left - width;
        self.text(&time, &font, left, middle, width, quiet)
    }

    fn spot(
        &self,
        spot: Spot,
        area: [i32; 4],
        prompt: Option<&Prompt>,
        is_last: bool,
        view: CardView,
        scale: f32,
    ) -> Result<()> {
        let tones = self.tones();
        let [left, top, right, bottom] = area.map(|side| side as f32);
        let middle = at((left + right) / 2.0, (top + bottom) / 2.0);
        let half = at((right - left) / 2.0, (bottom - top) / 2.0);
        let is_hot = view.hover == Some(spot);
        let words = |text: &str, colour| {
            let font = self.font(14.0 * scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let width = self.width(text, &font)?;
            self.text(text, &font, middle.x - width / 2.0, middle.y, width, colour)
        };
        match (spot, prompt) {
            (Spot::Yes, Some(prompt)) => {
                let strength = if view.is_armed { 1.0 } else { 0.45 };
                let share = if is_hot { 0.62 } else { 0.78 };
                let back = mix(self.colour, share, NIGHT);
                self.block(middle, half.x, half.y, half.y, back, strength)?;
                words(if is_last { prompt.yes } else { prompt.more }, WHITE)
            }
            (Spot::No, Some(prompt)) => {
                let strength = if is_hot { 0.34 } else { 0.2 };
                self.block(middle, half.x, half.y, half.y, tones.quiet, strength)?;
                words(prompt.no, tones.text)
            }
            (Spot::Yes | Spot::No, None) => Ok(()),
            (Spot::Stop, _) => {
                let size = if is_hot { 14.5 } else { 13.0 } * scale;
                self.circle(middle, size, tones.text, 1.0)?;
                let half = 5.0 * scale;
                self.block(middle, half, half, 2.0 * scale, tones.back, 1.0)
            }
            (Spot::Close, _) => {
                if is_hot {
                    self.circle(middle, 14.0 * scale, tones.quiet, 0.25)?;
                }
                let arm = 4.5 * scale;
                for way in [-arm, arm] {
                    let ends = [
                        at(middle.x - arm, middle.y - way),
                        at(middle.x + arm, middle.y + way),
                    ];
                    let line = polygon(&self.factory, &ends)?;
                    self.stroke(&line, tones.quiet, 1.8 * scale, 1.0)?;
                }
                Ok(())
            }
        }
    }

    /// Draws what lies between two heights of a longer text.
    pub(super) fn part(
        &self,
        text: &IDWriteTextLayout,
        place: Vector2,
        (from, to): (f32, f32),
        width: f32,
        colour: Rgb,
    ) -> Result<()> {
        let brush = self.brush(colour, 1.0)?;
        let shown = D2D_RECT_F {
            left: place.x,
            top: place.y,
            right: place.x + width,
            bottom: place.y + to - from,
        };
        let start = at(place.x, place.y - from);
        // SAFETY: everything outlives the calls, and the push has its pop.
        unsafe {
            self.target
                .PushAxisAlignedClip(&shown, D2D1_ANTIALIAS_MODE_ALIASED);
            let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            self.target.DrawTextLayout(start, text, &brush, options);
            self.target.PopAxisAlignedClip();
        }
        Ok(())
    }

    /// Text that breaks into lines, even inside a very long word.
    pub(super) fn paragraph(&self, text: &str, size: f32, width: f32) -> Result<IDWriteTextLayout> {
        let font = self.font(size, DWRITE_FONT_WEIGHT_NORMAL)?;
        let text: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the layout keeps its own copy of the text.
        unsafe {
            let layout = self
                .letters
                .CreateTextLayout(&text, &font, width, 1_000_000.0)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            Ok(layout)
        }
    }

    fn rows(&self, details: &[Detail], width: f32, scale: f32) -> Result<IDWriteTextLayout> {
        let mut text = String::new();
        let mut names = Vec::new();
        for detail in details {
            if !text.is_empty() {
                text.push('\n');
            }
            let start = text.encode_utf16().count();
            text.push_str(detail.name);
            text.push_str(":  ");
            names.push(range(start as u32, text.encode_utf16().count() as u32));
            text.push_str(detail.value.expose());
        }
        let layout = self.paragraph(&text, 13.0 * scale, width)?;
        for name in names {
            // SAFETY: takes plain values.
            unsafe { layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, name) }?;
        }
        Ok(layout)
    }
}

fn plan(title: IDWriteTextLayout, title_height: f32, height: f32, scale: f32) -> CardPlan {
    let icon_height = cloud_size(scale * ICON).1 as f32;
    CardPlan {
        width: ((WIDTH + 2.0 * EDGE) * scale).ceil() as i32,
        height: (height + 2.0 * EDGE * scale).ceil() as i32,
        icon: (
            ((EDGE + 8.0) * scale) as i32,
            ((EDGE + HEADER / 2.0) * scale - icon_height / 2.0) as i32,
        ),
        spots: Vec::new(),
        pages: vec![(0.0, 0.0)],
        page_height: 0.0,
        title,
        title_height,
        details: None,
    }
}

/// The button at the top right.
fn round_button(scale: f32) -> [i32; 4] {
    let right = EDGE + WIDTH - 10.0;
    let middle = EDGE + HEADER / 2.0;
    [right - 36.0, middle - 18.0, right, middle + 18.0].map(|side| (side * scale).round() as i32)
}

fn range(start: u32, end: u32) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE {
        startPosition: start,
        length: end - start,
    }
}

fn height_of(text: &IDWriteTextLayout) -> Result<f32> {
    Ok(line_heights(text)?.iter().sum())
}

fn line_heights(text: &IDWriteTextLayout) -> Result<Vec<f32>> {
    let mut count = 0;
    // SAFETY: `count` is valid for writing. Without room for the lines this
    // fails, but it still counts them.
    let _ = unsafe { text.GetLineMetrics(None, &mut count) };
    let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
    // SAFETY: there is room for `count` lines.
    unsafe { text.GetLineMetrics(Some(&mut lines), &mut count) }?;
    Ok(lines.iter().map(|line| line.height).collect())
}

/// Splits lines into pages, without cutting through a line.
fn split(lines: &[f32], limit: f32) -> Vec<(f32, f32)> {
    let mut pages = Vec::new();
    let (mut start, mut end) = (0.0, 0.0);
    for line in lines {
        if end > start && end + line - start > limit {
            pages.push((start, end));
            start = end;
        }
        end += line;
    }
    pages.push((start, end));
    pages
}

#[cfg(test)]
mod tests {
    use skymitt_core::PrivateText;

    use super::*;
    use crate::paint::tests::Sheet;

    fn prompt(text: &str) -> Prompt {
        let detail = |name, value: &str| Detail {
            name,
            value: PrivateText::new(value),
        };
        Prompt {
            question: "This may send something. Are you sure?",
            details: vec![
                detail("Click", "“Send”"),
                detail("App", "example.exe"),
                detail("Window", "Lunch on Friday - Message"),
                detail("Text", text),
            ],
            yes: "Yes, do it",
            no: "No",
            more: "Show the rest",
            hint: "Yes: Ctrl+Shift+Y   No: Esc",
        }
    }

    #[test]
    fn pages_show_every_line_once() {
        let pages = split(&[10.0; 23], 45.0);
        assert_eq!(pages.len(), 6);
        assert_eq!((pages[0].0, pages[5].1), (0.0, 230.0));
        assert!(pages.windows(2).all(|two| two[0].1 == two[1].0));
        assert!(pages.iter().all(|(from, to)| to - from <= 45.0));
        assert_eq!(split(&[90.0, 90.0], 45.0).len(), 2, "huge lines");
        assert_eq!(split(&[], 45.0), [(0.0, 0.0)]);
    }

    #[test]
    fn a_long_text_needs_more_pages_and_the_box_stays_small() {
        let painter = Painter::new(Colour::Sky, false).expect("Direct2D");
        for scale in [1.0, 1.5] {
            let plan = |text: &str| painter.plan_question(&prompt(text), scale).expect("a plan");
            assert_eq!(plan("Hi").pages(), 1);
            let long = plan(&"x".repeat(4000));
            assert!(long.pages() > 3, "{}", long.pages());
            assert!(long.height as f32 <= 420.0 * scale, "{}", long.height);
        }
    }

    #[test]
    fn every_button_is_inside_the_box_and_they_do_not_overlap() {
        let painter = Painter::new(Colour::Sky, false).expect("Direct2D");
        let plan = painter.plan_question(&prompt("Hi"), 1.25).expect("a plan");
        assert_eq!(plan.spots.len(), 3);
        for (spot, [left, top, right, bottom]) in &plan.spots {
            assert!(*left >= 0 && *top >= 0 && *right <= plan.width && *bottom <= plan.height);
            for (x, y) in [(*left, *top), (*right - 1, *bottom - 1)] {
                assert_eq!(plan.spot_at(x, y), Some(*spot));
            }
        }
        assert_eq!(plan.spot_at(0, 0), None);
    }

    /// Set SKYMITT_CARDS to a file name to look at them.
    #[test]
    fn pictures_of_the_box_for_a_person_to_check() {
        let Ok(file) = std::env::var("SKYMITT_CARDS") else {
            return;
        };
        let mut sheet = Sheet::new(880, 920);
        let short = prompt("See you at noon");
        let long = prompt(&"Hello Sam, ↵\nsee you on Friday at noon. ".repeat(12));
        let spoken = "Done. Your playlist is running, and I turned the volume down a little.";
        for (half, is_dark) in [(0, false), (460, true)] {
            let painter = Painter::new(Colour::Sky, is_dark).expect("Direct2D");
            let mut canvas = Canvas::new(1, 1).expect("memory");
            for (prompt, x, y) in [(Some(&short), 0, 0), (Some(&long), 440, 0), (None, 0, 310)] {
                let (plan, mood) = match prompt {
                    Some(prompt) => (painter.plan_question(prompt, 1.0), Mood::Waiting),
                    None => (painter.plan_message(spoken, 1.0), Mood::Speaking),
                };
                let plan = plan.expect("a plan");
                let view = CardView {
                    page: 0,
                    is_armed: true,
                    seconds_left: 28,
                    hover: None,
                };
                painter
                    .card(&mut canvas, &plan, prompt, view, 1.0)
                    .expect("a picture");
                let pixels = canvas.pixels(plan.width, plan.height);
                sheet.put(&pixels, plan.width as usize, x, half + y);
                let (wide, high) = cloud_size(ICON);
                let cloud = Canvas::new(wide, high).expect("memory");
                painter.cloud(&cloud, 0, mood, 0.4, ICON).expect("a cloud");
                let (left, top) = (plan.icon.0 as usize, plan.icon.1 as usize);
                sheet.put(
                    &cloud.pixels(wide, high),
                    wide as usize,
                    x + left,
                    half + y + top,
                );
            }
        }
        sheet.save(&file);
    }
}
