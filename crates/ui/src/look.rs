//! Colours, letters and the mark. The colours are those of the cloud.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
use std::path::Path;
use std::sync::Arc;

use eframe::egui::epaint::{CornerRadius, Shadow};
use eframe::egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Shape,
    Stroke, TextStyle, Theme, Vec2, Visuals, pos2, vec2,
};

pub const SKY: Color32 = Color32::from_rgb(0x17, 0x87, 0xe8);
const INK: Color32 = Color32::from_rgb(0x0a, 0x22, 0x2d);
const PALE: Color32 = Color32::from_rgb(0xa8, 0xdc, 0xf5);
const CLOUD: Color32 = Color32::from_rgb(0xea, 0xf6, 0xfb);

/// The second kind of letters, for titles and buttons.
const STRONG: &str = "strong";

/// The colours of one theme.
#[derive(Debug, Clone, Copy)]
pub struct Colours {
    pub page: Color32,
    /// Behind the menu, and behind cards.
    pub soft: Color32,
    pub card: Color32,
    pub line: Color32,
    pub text: Color32,
    pub quiet: Color32,
    /// The most important button. White is written on it.
    pub main: Color32,
    pub main_hovered: Color32,
    /// The chosen one of several.
    pub chosen: Color32,
    /// Words and lines in the colour of the sky.
    pub sky: Color32,
    pub good: Color32,
    pub bad: Color32,
}

const LIGHT: Colours = Colours {
    page: Color32::WHITE,
    soft: CLOUD,
    card: Color32::WHITE,
    line: Color32::from_rgb(0xc9, 0xdf, 0xea),
    text: INK,
    quiet: Color32::from_rgb(0x4a, 0x63, 0x6f),
    main: Color32::from_rgb(0x0f, 0x6f, 0xc6),
    main_hovered: Color32::from_rgb(0x0b, 0x5d, 0xaa),
    chosen: Color32::from_rgb(0xd6, 0xec, 0xfb),
    sky: Color32::from_rgb(0x0b, 0x62, 0xb3),
    good: Color32::from_rgb(0x0a, 0x73, 0x40),
    bad: Color32::from_rgb(0xb8, 0x33, 0x16),
};

const DARK: Colours = Colours {
    page: Color32::from_rgb(0x07, 0x1a, 0x23),
    soft: INK,
    card: Color32::from_rgb(0x0f, 0x2e, 0x3c),
    line: Color32::from_rgb(0x23, 0x4a, 0x5b),
    text: CLOUD,
    quiet: Color32::from_rgb(0xa3, 0xbd, 0xc9),
    main: Color32::from_rgb(0x0f, 0x6f, 0xc6),
    main_hovered: Color32::from_rgb(0x17, 0x75, 0xca),
    chosen: Color32::from_rgb(0x15, 0x47, 0x63),
    sky: Color32::from_rgb(0x7c, 0xc4, 0xfb),
    good: Color32::from_rgb(0x5f, 0xd6, 0x9b),
    bad: Color32::from_rgb(0xff, 0x9a, 0x80),
};

impl Colours {
    pub fn of(ctx: &Context) -> Self {
        Self::in_theme(ctx.theme())
    }

    fn in_theme(theme: Theme) -> Self {
        match theme {
            Theme::Light => LIGHT,
            Theme::Dark => DARK,
        }
    }
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

/// The letters of Windows itself.
pub fn fonts() -> Result<FontDefinitions, String> {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let folder = Path::new(&windows).join("Fonts");
    let mut fonts = FontDefinitions::empty();
    for (name, file) in [("text", "segoeui.ttf"), (STRONG, "seguisb.ttf")] {
        let letters = std::fs::read(folder.join(file))
            .map_err(|_| format!("the letters of Windows are missing: {file}"))?;
        let letters = Arc::new(FontData::from_owned(letters));
        fonts.font_data.insert(name.to_owned(), letters);
    }
    let text = vec!["text".to_owned()];
    let families = &mut fonts.families;
    families.insert(FontFamily::Proportional, text.clone());
    families.insert(FontFamily::Monospace, text);
    families.insert(
        FontFamily::Name(STRONG.into()),
        vec![STRONG.to_owned(), "text".to_owned()],
    );
    Ok(fonts)
}

pub fn apply(ctx: &Context, fonts: FontDefinitions) {
    ctx.set_fonts(fonts);
    for theme in [Theme::Light, Theme::Dark] {
        let colours = Colours::in_theme(theme);
        ctx.set_visuals_of(theme, visuals(theme, colours));
        ctx.style_mut_of(theme, |style| {
            style.text_styles = [
                (TextStyle::Small, FontId::proportional(13.0)),
                (TextStyle::Body, FontId::proportional(15.0)),
                (TextStyle::Monospace, FontId::proportional(15.0)),
                (TextStyle::Button, strong(15.0)),
                (TextStyle::Heading, strong(30.0)),
            ]
            .into();
            style.spacing.item_spacing = vec2(10.0, 8.0);
            style.spacing.button_padding = vec2(16.0, 8.0);
            style.spacing.interact_size = vec2(40.0, 36.0);
            // Words on buttons and cards should not look like something to mark.
            style.interaction.selectable_labels = false;
        });
    }
}

fn visuals(theme: Theme, colours: Colours) -> Visuals {
    let mut visuals = match theme {
        Theme::Light => Visuals::light(),
        Theme::Dark => Visuals::dark(),
    };
    visuals.panel_fill = colours.page;
    visuals.window_fill = colours.card;
    visuals.text_edit_bg_color = Some(colours.card);
    visuals.hyperlink_color = colours.sky;
    visuals.weak_text_color = Some(colours.quiet);
    visuals.error_fg_color = colours.bad;
    visuals.selection.bg_fill = SKY.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.5, colours.sky);
    visuals.popup_shadow = Shadow::NONE;
    let widgets = &mut visuals.widgets;
    for (widget, fill, line) in [
        (&mut widgets.noninteractive, colours.card, colours.line),
        (&mut widgets.inactive, colours.card, colours.line),
        (&mut widgets.hovered, colours.chosen, colours.sky),
        (&mut widgets.active, colours.chosen, colours.sky),
        (&mut widgets.open, colours.chosen, colours.sky),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, line);
        widget.fg_stroke = Stroke::new(1.5, colours.text);
        widget.corner_radius = CornerRadius::same(18);
        widget.expansion = 0.0;
    }
    visuals
}

/// Points on a part of a circle, in the space of the mark.
fn arc(middle: Pos2, radius: f32, from: f32, to: f32) -> impl Iterator<Item = Pos2> {
    const STEPS: u8 = 10;
    (0..=STEPS).map(move |step| {
        let angle = from + (to - from) * f32::from(step) / f32::from(STEPS);
        middle + radius * Vec2::angled(angle)
    })
}

/// The mark: a mitten whose fingers are a cloud. The same shapes as in
/// `docs/brand`, upright on a square of 256. `turn` is in radians.
pub fn mark(painter: &Painter, place: Rect, turn: f32, is_on_sky: bool) {
    let is_dark = painter.ctx().theme() == Theme::Dark;
    let (hand, cuff) = match (is_on_sky, is_dark) {
        (true, _) => (Color32::WHITE, PALE),
        (false, true) => (SKY, PALE),
        (false, false) => (SKY, INK),
    };
    let scale = place.width() / 256.0;
    let middle = pos2(128.0, 128.0);
    let (sin, cos) = turn.sin_cos();
    let put = |point: Pos2| {
        let away = point - middle;
        let turned = vec2(away.x * cos - away.y * sin, away.x * sin + away.y * cos);
        place.center() + scale * turned
    };
    let circle = |x, y, radius: f32| Shape::circle_filled(put(pos2(x, y)), radius * scale, hand);
    let flat = |points: Vec<Pos2>, colour| {
        let points = points.into_iter().map(put).collect();
        Shape::convex_polygon(points, colour, Stroke::NONE)
    };
    let mut palm = vec![pos2(165.0, 84.0), pos2(165.0, 165.0), pos2(140.0, 184.0)];
    palm.extend(arc(pos2(80.0, 150.0), 34.0, FRAC_PI_2, 2.0 * FRAC_PI_2));
    palm.push(pos2(46.0, 84.0));
    // From the base of the palm to the tip of the thumb.
    let mut thumb = vec![pos2(110.0, 184.0), pos2(110.0, 171.4)];
    thumb.push(pos2(192.7, 88.7));
    thumb.extend(arc(pos2(209.0, 105.0), 23.0, -3.0 * FRAC_PI_4, FRAC_PI_4));
    thumb.extend(arc(pos2(145.9, 144.0), 40.0, FRAC_PI_4, FRAC_PI_2));
    let mut band: Vec<_> = arc(pos2(144.0, 216.0), 16.0, -FRAC_PI_2, FRAC_PI_2).collect();
    band.extend(arc(pos2(76.0, 216.0), 16.0, FRAC_PI_2, TAU - FRAC_PI_2));
    painter.extend([
        flat(palm, hand),
        flat(thumb, hand),
        circle(70.0, 84.0, 34.0),
        circle(110.0, 58.0, 40.0),
        circle(147.0, 85.0, 29.0),
        flat(band, cuff),
    ]);
}

/// How far the mark is turned in the logo.
pub const TURN: f32 = -0.21;

#[cfg(test)]
mod tests {
    use super::*;

    /// How well one colour can be read on another, from 1 to 21 (WCAG 2).
    fn contrast(one: Color32, other: Color32) -> f32 {
        let light = |colour: Color32| {
            let part = |value: u8| {
                let value = f32::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(colour.r()) + 0.7152 * part(colour.g()) + 0.0722 * part(colour.b())
        };
        let (one, other) = (light(one), light(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn all_words_can_be_read() {
        for colours in [LIGHT, DARK] {
            for under in [colours.page, colours.soft, colours.card, colours.chosen] {
                for words in [
                    colours.text,
                    colours.quiet,
                    colours.sky,
                    colours.good,
                    colours.bad,
                ] {
                    let contrast = contrast(words, under);
                    assert!(contrast >= 4.5, "{words:?} on {under:?}: {contrast}");
                }
            }
            for button in [colours.main, colours.main_hovered] {
                let contrast = contrast(Color32::WHITE, button);
                assert!(contrast >= 4.5, "white on {button:?}: {contrast}");
            }
        }
    }

    #[test]
    fn windows_has_the_letters() {
        assert_eq!(fonts().expect("the letters").font_data.len(), 2);
    }
}
