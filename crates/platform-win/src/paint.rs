//! Draws the agent's cloud and pointer into memory.

mod card;
mod marks;

use std::ffi::c_void;
use std::ptr;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::core::{Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::motion::{Dot, Point, sway};

pub(crate) use card::{CardPlan, CardView, ICON};

/// What the agent is doing. Each one has its own picture, not only a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Ready,
    Thinking,
    Working,
    Typing,
    Speaking,
    /// Nothing happens until the user answers.
    Waiting,
    Stopped,
}

impl Mood {
    /// Whether there is something to stop.
    pub(crate) fn is_busy(self) -> bool {
        !matches!(self, Self::Ready | Self::Speaking | Self::Stopped)
    }

    pub(crate) fn is_animated(self) -> bool {
        !matches!(self, Self::Ready | Self::Stopped)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Colour {
    #[default]
    Sky,
    Coral,
    Green,
    Plum,
}

impl Colour {
    fn rgb(self) -> Rgb {
        let hex: u32 = match self {
            Self::Sky => 0x1787e8,
            Self::Coral => 0xf4502f,
            Self::Green => 0x0f9a55,
            Self::Plum => 0xa0307f,
        };
        [hex >> 16, hex >> 8, hex].map(|part| (part & 0xff) as f32 / 255.0)
    }
}

type Rgb = [f32; 3];

const WHITE: Rgb = [1.0; 3];
const INK: Rgb = [0.04, 0.11, 0.145];
const NIGHT: Rgb = [0.024, 0.071, 0.122];
const VIOLET: Rgb = [0.165, 0.059, 0.627];
const GREY: Rgb = [0.663, 0.718, 0.745];

/// `share` of the first colour, the rest of the second.
fn mix(first: Rgb, share: f32, second: Rgb) -> Rgb {
    [0, 1, 2].map(|i| first[i] * share + second[i] * (1.0 - share))
}

/// The drawing uses units of its own. The middle of the cloud is here.
const CLOUD_MIDDLE: Vector2 = Vector2 { x: 15.0, y: 10.0 };
const CLOUD_WIDTH: f32 = 96.0;
const CLOUD_HEIGHT: f32 = 66.0;
const CLOUD_SCALE: f32 = CLOUD_WIDTH / 78.0;
const CLOUD_LEFT: f32 = 24.0;
const CLOUD_TOP: f32 = 19.0;

const PILL_TOP: f32 = 59.0;
const PILL_HEIGHT: f32 = 34.0;
const PILL_PADDING: f32 = 14.0;
const GAP: f32 = 9.0;
const KEY: &str = "Ctrl+C";
const KEY_PADDING: f32 = 6.0;
const BUTTON: f32 = 26.0;
const LABEL_LIMIT: f32 = 320.0;
/// Room for edges and shadows around the dock.
const MARGIN: f32 = 8.0;

/// Everything in the cloud starts again after this many seconds, so that its
/// pictures can be used again.
pub(crate) const CLOUD_LOOP: f32 = 6.0;

/// Width and height of the picture of the cloud, in pixels.
pub(crate) fn cloud_size(scale: f32) -> (i32, i32) {
    let pixels = |size: f32| ((size + 2.0 * MARGIN) * scale).ceil() as i32;
    (pixels(CLOUD_WIDTH), pixels(CLOUD_HEIGHT))
}

/// The stop button is drawn smaller than the area that reacts.
pub(crate) const BUTTON_AREA: f32 = 44.0;

/// Where the parts of the dock are, in pixels from its top left corner.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DockPlan {
    pub width: i32,
    pub height: i32,
    /// The label starts here and hides the bottom of the cloud.
    pub label_top: i32,
    /// The middle of the stop button, if there is one.
    pub button: Option<Point>,
    label: String,
    label_width: f32,
    key_width: f32,
    pill_width: f32,
}

/// One picture of the pointer.
#[derive(Debug, Clone)]
pub(crate) struct PointerView {
    pub mood: Mood,
    pub tip: Point,
    pub lean: f32,
    /// The pointer gets a little smaller while it clicks.
    pub is_pressed: bool,
    pub tail: Vec<Dot>,
    /// How far the puff after a click is, from 0 to 1.
    pub puff: Option<f32>,
}

impl PointerView {
    /// The area that the picture needs, in pixels: left, top, right, bottom.
    pub(crate) fn area(&self, scale: f32) -> [i32; 4] {
        let reach = if self.puff.is_some() { 48.0 } else { 44.0 } * scale;
        let points = || self.tail.iter().map(|dot| &dot.place).chain([&self.tip]);
        let least = |of: fn(&Point) -> f32| points().map(of).fold(f32::MAX, f32::min) - reach;
        let most = |of: fn(&Point) -> f32| points().map(of).fold(f32::MIN, f32::max) + reach;
        [
            least(|p| p.x).floor() as i32,
            least(|p| p.y).floor() as i32,
            most(|p| p.x).ceil() as i32,
            most(|p| p.y).ceil() as i32,
        ]
    }
}

/// A picture in memory, with a transparent background.
pub(crate) struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    #[cfg(test)]
    bits: *const u32,
    width: i32,
    height: i32,
}

impl Canvas {
    pub(crate) fn new(width: i32, height: i32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative means that the first row is the top one.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = ptr::null_mut();
        // SAFETY: `info` describes the bitmap and `bits` is valid for writing.
        // Everything made here is freed once, below or in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .inspect_err(|_| {
                    let _ = DeleteDC(dc);
                })?;
            let before = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                before,
                #[cfg(test)]
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    /// Makes room for a picture of this size. Never gets smaller, so a moving
    /// tail does not ask for new memory all the time.
    fn grow(&mut self, width: i32, height: i32) -> Result<()> {
        if width > self.width || height > self.height {
            *self = Self::new(width.max(self.width), height.max(self.height))?;
        }
        Ok(())
    }

    pub(crate) fn dc(&self) -> HDC {
        self.dc
    }

    /// Blue, green, red and opacity of each pixel, from the top left.
    #[cfg(test)]
    pub(crate) fn pixels(&self, width: i32, height: i32) -> Vec<[u8; 4]> {
        assert!(width <= self.width && height <= self.height);
        let all = (self.width * self.height) as usize;
        // SAFETY: the bitmap has exactly this many pixels and lives as long as
        // `self`. Drawing has ended, because `frame` ended it.
        let bits = unsafe { std::slice::from_raw_parts(self.bits, all) };
        bits.chunks(self.width as usize)
            .take(height as usize)
            .flat_map(|row| &row[..width as usize])
            .map(|pixel| pixel.to_le_bytes())
            .collect()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: we made these, and nothing uses them any more.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub(crate) struct Painter {
    target: ID2D1DCRenderTarget,
    factory: ID2D1Factory,
    round: ID2D1StrokeStyle,
    cloud: ID2D1PathGeometry,
    dart: ID2D1PathGeometry,
    dart_light: ID2D1PathGeometry,
    dart_dark: ID2D1PathGeometry,
    beam: ID2D1PathGeometry,
    letters: IDWriteFactory,
    colour: Rgb,
    is_dark: bool,
}

impl Painter {
    pub(crate) fn new(colour: Colour, is_dark: bool) -> Result<Self> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            // The pictures are small and must end up in normal memory anyway.
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            // One unit is one pixel. We do the scaling.
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let round = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        // SAFETY: plain creation calls with valid descriptions.
        let (factory, target, round, letters) = unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&properties)?;
            // Coloured letter edges need to know the background. We have none.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let round = factory.CreateStrokeStyle(&round, None)?;
            let letters: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            (factory, target, round, letters)
        };
        let outline = |points: &[(f32, f32)]| {
            let points: Vec<_> = points.iter().map(|(x, y)| at(*x, *y)).collect();
            polygon(&factory, &points)
        };
        Ok(Self {
            cloud: shape(&factory, cloud)?,
            beam: shape(&factory, beam)?,
            dart: outline(&[(1.0, 1.0), (22.0, 9.0), (12.5, 12.5), (9.0, 22.0)])?,
            dart_light: outline(&[(1.0, 1.0), (12.5, 12.5), (9.0, 22.0)])?,
            dart_dark: outline(&[(1.0, 1.0), (22.0, 9.0), (12.5, 12.5)])?,
            target,
            factory,
            round,
            letters,
            colour: colour.rgb(),
            is_dark,
        })
    }

    /// Finds the size of the dock before it is drawn.
    pub(crate) fn plan_dock(&self, mood: Mood, label: &str, scale: f32) -> Result<DockPlan> {
        let font = self.font(14.0 * scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let small = self.font(12.0 * scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        // One line, whatever the label holds.
        let mut label: String = label
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let mut label_width = self.width(&label, &font)?;
        while label_width > LABEL_LIMIT * scale {
            let letters = label.trim_end_matches('…').chars().count();
            let share = LABEL_LIMIT * scale / label_width;
            let keep = ((letters as f32 * share) as usize).min(letters.saturating_sub(1));
            label = label.chars().take(keep).chain(['…']).collect();
            label_width = self.width(&label, &font)?;
        }
        let key_width = self.width(KEY, &small)? + 2.0 * KEY_PADDING * scale;
        let mut pill_width = label_width + 2.0 * PILL_PADDING * scale;
        if mood.is_busy() {
            // The button sits closer to the edge than the text.
            pill_width += key_width + (2.0 * GAP + BUTTON - GAP) * scale;
        }
        let width = pill_width.max(CLOUD_WIDTH * scale) + 2.0 * MARGIN * scale;
        let button = mood.is_busy().then(|| Point {
            x: (width + pill_width) / 2.0 - 18.0 * scale,
            y: (MARGIN + PILL_TOP + PILL_HEIGHT / 2.0) * scale,
        });
        Ok(DockPlan {
            width: width.ceil() as i32,
            height: ((PILL_TOP + PILL_HEIGHT + 2.0 * MARGIN) * scale).ceil() as i32,
            label_top: (PILL_TOP * scale) as i32,
            button,
            label,
            label_width,
            key_width,
            pill_width,
        })
    }

    /// Draws the cloud alone. It takes `cloud_size` pixels, from `top` down.
    pub(crate) fn cloud(
        &self,
        canvas: &Canvas,
        top: i32,
        mood: Mood,
        seconds: f32,
        scale: f32,
    ) -> Result<()> {
        let (width, height) = cloud_size(scale);
        self.frame(canvas, top, width, height, || {
            let unit = CLOUD_SCALE * scale;
            let grown = match mood {
                Mood::Waiting => 1.0 + 0.09 * sway(seconds, CLOUD_LOOP / 4.0),
                _ => 1.0,
            };
            let origin = at(
                MARGIN * scale + CLOUD_LEFT * unit,
                MARGIN * scale + CLOUD_TOP * unit,
            );
            self.place(around(CLOUD_MIDDLE, grown, 0.0), unit, origin);
            self.glass(mood, seconds)?;
            self.sign(mood, seconds)?;
            self.reset();
            Ok(())
        })
    }

    /// Draws the label. It takes the whole width of the dock.
    pub(crate) fn label(
        &self,
        canvas: &mut Canvas,
        plan: &DockPlan,
        mood: Mood,
        scale: f32,
    ) -> Result<()> {
        canvas.grow(plan.width, plan.height - plan.label_top)?;
        self.frame(canvas, 0, plan.width, plan.height - plan.label_top, || {
            self.pill(plan, mood, scale)
        })
    }

    /// Draws the stop button, in the middle of its area.
    pub(crate) fn button(&self, canvas: &mut Canvas, scale: f32) -> Result<()> {
        let size = (BUTTON_AREA * scale).ceil() as i32;
        canvas.grow(size, size)?;
        self.frame(canvas, 0, size, size, || {
            let middle = at(size as f32 / 2.0, size as f32 / 2.0);
            // Invisible, but Windows sends clicks to every pixel that is not
            // fully transparent.
            self.circle(middle, size as f32 / 2.0, WHITE, 1.0 / 255.0)?;
            let (disc, square) = if self.is_dark {
                (WHITE, INK)
            } else {
                (INK, WHITE)
            };
            self.circle(middle, BUTTON / 2.0 * scale, disc, 1.0)?;
            let half = 5.0 * scale;
            self.block(middle, half, half, 2.0 * scale, square, 1.0)
        })
    }

    /// Draws the pointer, its tail and its puff. The picture starts at the top
    /// left of `view.area`.
    pub(crate) fn pointer(
        &self,
        canvas: &mut Canvas,
        view: &PointerView,
        seconds: f32,
        scale: f32,
    ) -> Result<()> {
        let [left, top, right, bottom] = view.area(scale);
        let here = |p: &Point| at(p.x - left as f32, p.y - top as f32);
        canvas.grow(right - left, bottom - top)?;
        self.frame(canvas, 0, right - left, bottom - top, || {
            for dot in &view.tail {
                let place = here(&dot.place);
                // Behind the middle of the dart and not behind its tip.
                let place = at(place.x + 8.0 * scale, place.y + 8.0 * scale);
                let radius = (0.8 + 3.2 * dot.strength) * scale;
                self.circle(place, radius, self.colour, 0.75 * dot.strength)?;
            }
            let tip = here(&view.tip);
            if let Some(part) = view.puff {
                let size = (0.2 + 0.8 * ease_out(part)) * 70.0 / 84.0 * scale;
                let origin = at(tip.x - CLOUD_MIDDLE.x * size, tip.y - CLOUD_MIDDLE.y * size);
                self.place(Matrix3x2::identity(), size, origin);
                self.stroke(&self.cloud, WHITE, 7.0, 1.0 - part)?;
                self.stroke(&self.cloud, self.colour, 4.0, 1.0 - part)?;
            }
            let size = if view.is_pressed { 0.8 } else { 1.0 };
            self.place(around(at(0.0, 0.0), size, view.lean), scale, tip);
            match view.mood {
                Mood::Stopped => {}
                Mood::Typing => self.text_bar(blink(seconds))?,
                mood => {
                    self.stroke(&self.dart, INK, 10.0, 0.28)?;
                    self.stroke(&self.dart, WHITE, 8.0, 1.0)?;
                    self.small_dart()?;
                    if mood == Mood::Waiting {
                        self.circle(at(27.0, -3.0), 9.75, INK, 1.0)?;
                        self.circle(at(27.0, -3.0), 8.25, WHITE, 1.0)?;
                        self.centred("?", 13.0, at(27.0, -3.0), INK)?;
                    }
                }
            }
            self.reset();
            Ok(())
        })
    }

    fn glass(&self, mood: Mood, seconds: f32) -> Result<()> {
        let is_stopped = mood == Mood::Stopped;
        if mood == Mood::Waiting {
            self.stroke(&self.cloud, mix(self.colour, 0.6, NIGHT), 9.0, 1.0)?;
        } else {
            self.stroke(&self.cloud, INK, 5.0, 0.2)?;
        }
        if is_stopped {
            self.fill(&self.cloud, GREY, 1.0)?;
        } else {
            let stops = [
                stop(0.0, mix(self.colour, 0.42, WHITE), 1.0),
                stop(1.0, self.colour, 1.0),
            ];
            let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: at(0.0, -13.0),
                endPoint: at(0.0, 31.0),
            };
            // SAFETY: valid descriptions, between BeginDraw and EndDraw.
            unsafe {
                let stops = self.target.CreateGradientStopCollection(
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )?;
                let brush = self.target.CreateLinearGradientBrush(&line, None, &stops)?;
                self.target.FillGeometry(&self.cloud, &brush, None);
            }
            let deep = mix(self.colour, 0.7, VIOLET);
            self.light(at(17.0, 29.0), at(30.0, 17.0), deep, 0.8)?;
        }
        let (across, strength) = if is_stopped {
            (0.5, 0.42)
        } else {
            (sway(seconds, CLOUD_LOOP / 2.0), 0.85)
        };
        let (dx, dy) = (-3.0 + 7.0 * across, 2.0 - 4.0 * across);
        for (x, y, rx, ry) in [
            (-7.0, 17.0, 13.0, 13.0),
            (7.0, -3.0, 17.0, 12.0),
            (33.0, 4.0, 13.0, 12.0),
            (38.0, 24.0, 10.0, 9.0),
        ] {
            self.light(at(x + dx, y + dy), at(rx, ry), WHITE, strength)?;
        }
        let edge = if mood == Mood::Waiting { 4.0 } else { 2.6 };
        self.stroke(&self.cloud, WHITE, edge, 1.0)
    }

    /// A soft spot of light that ends at the edge of the cloud.
    fn light(&self, middle: Vector2, reach: Vector2, colour: Rgb, strength: f32) -> Result<()> {
        let stops = [stop(0.0, colour, strength), stop(1.0, colour, 0.0)];
        let spot = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: middle,
            gradientOriginOffset: at(0.0, 0.0),
            radiusX: reach.x,
            radiusY: reach.y,
        };
        // SAFETY: valid descriptions, between BeginDraw and EndDraw.
        unsafe {
            let stops = self.target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.target.CreateRadialGradientBrush(&spot, None, &stops)?;
            self.target.FillGeometry(&self.cloud, &brush, None);
        }
        Ok(())
    }

    /// The picture inside the cloud.
    fn sign(&self, mood: Mood, seconds: f32) -> Result<()> {
        let dark = mix(self.colour, 0.42, NIGHT);
        match mood {
            Mood::Ready | Mood::Working => {
                self.shift(4.5, 1.0);
                self.small_dart()
            }
            Mood::Thinking => [3.0, 15.0, 27.0].iter().enumerate().try_for_each(|(i, x)| {
                let part = (seconds - 0.15 * i as f32).rem_euclid(1.0);
                let strength = 1.0 - 0.5 * ((part - 0.3).abs() / 0.3).min(1.0);
                self.circle(at(*x, 12.0), 4.6, dark, strength)
            }),
            Mood::Typing => {
                self.shift(15.0, 10.0);
                let strength = if blink(seconds) { 1.0 } else { 0.35 };
                self.stroke(&self.beam, dark, 3.6, strength)
            }
            Mood::Speaking => {
                let bars = [(3.5, 10.0, 0.0), (11.5, 20.0, 0.15), (19.5, 14.0, 0.3)];
                for (x, height, delay) in bars.into_iter().chain([(27.5, 22.0, 0.1)]) {
                    let part = 0.25 + 0.75 * sway(seconds + delay, 0.5);
                    let half = height / 2.0 * part;
                    self.block(at(x, 11.0), 2.5, half, 2.5_f32.min(half), dark, 1.0)?;
                }
                Ok(())
            }
            Mood::Waiting => self.centred("?", 27.0, at(15.0, 10.5), mix(self.colour, 0.3, NIGHT)),
            Mood::Stopped => self.block(at(15.0, 11.0), 9.0, 9.0, 4.0, dark, 1.0),
        }
    }

    fn small_dart(&self) -> Result<()> {
        let parts = [(&self.dart_dark, 0.14), (&self.dart_light, 0.42)];
        for (part, share) in parts {
            let colour = mix(self.colour, share, NIGHT);
            self.fill(part, colour, 1.0)?;
            self.stroke(part, colour, 4.0, 1.0)?;
        }
        Ok(())
    }

    fn text_bar(&self, is_on: bool) -> Result<()> {
        let strength = if is_on { 1.0 } else { 0.35 };
        self.stroke(&self.beam, INK, 9.0, 0.28 * strength)?;
        self.stroke(&self.beam, WHITE, 7.0, strength)?;
        self.stroke(&self.beam, mix(self.colour, 0.42, NIGHT), 3.4, strength)
    }

    fn pill(&self, plan: &DockPlan, mood: Mood, scale: f32) -> Result<()> {
        let (back, text) = if self.is_dark {
            ([0.063, 0.098, 0.118], WHITE)
        } else {
            (WHITE, [0.078, 0.141, 0.173])
        };
        let middle = at(
            plan.width as f32 / 2.0,
            (MARGIN + PILL_HEIGHT / 2.0) * scale,
        );
        let half = PILL_HEIGHT / 2.0 * scale;
        let half_width = plan.pill_width / 2.0;
        let edge = if self.is_dark {
            (WHITE, 0.3)
        } else {
            (INK, 0.16)
        };
        let around = half + 1.5 * scale;
        self.block(
            middle,
            half_width + 1.5 * scale,
            around,
            around,
            edge.0,
            edge.1,
        )?;
        self.block(middle, half_width, half, half, back, 0.94)?;

        let mut x = middle.x - half_width + PILL_PADDING * scale;
        let font = self.font(14.0 * scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        self.text(&plan.label, &font, x, middle.y, plan.label_width, text)?;
        if mood.is_busy() {
            x += plan.label_width + GAP * scale;
            let key = at(x + plan.key_width / 2.0, middle.y);
            let grey = [0.5, 0.56, 0.59];
            self.block(
                key,
                plan.key_width / 2.0,
                9.5 * scale,
                4.0 * scale,
                grey,
                0.25,
            )?;
            let small = self.font(12.0 * scale, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            x += KEY_PADDING * scale;
            self.text(KEY, &small, x, middle.y, plan.key_width, text)?;
        }
        Ok(())
    }

    /// Draws one whole picture, from `top` down. The canvas must have room.
    fn frame(
        &self,
        canvas: &Canvas,
        top: i32,
        width: i32,
        height: i32,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let area = RECT {
            left: 0,
            top,
            right: width,
            bottom: top + height,
        };
        // SAFETY: the canvas outlives the drawing, and Windows cuts off
        // whatever does not fit.
        // EndDraw follows BeginDraw even if something failed in between.
        unsafe {
            self.target.BindDC(canvas.dc, &area)?;
            self.target.BeginDraw();
            self.target.SetTransform(&Matrix3x2::identity());
            self.target.Clear(Some(&paint(WHITE, 0.0)));
            let drawn = draw();
            self.target.EndDraw(None, None)?;
            drawn
        }
    }

    /// Everything after this is first changed by `change`, then made `unit`
    /// times bigger, and then starts at `origin`.
    fn place(&self, change: Matrix3x2, unit: f32, origin: Vector2) {
        let place = Matrix3x2 {
            m11: unit,
            m12: 0.0,
            m21: 0.0,
            m22: unit,
            m31: origin.x,
            m32: origin.y,
        };
        // SAFETY: the matrix outlives the call.
        unsafe { self.target.SetTransform(&(change * place)) };
    }

    fn shift(&self, x: f32, y: f32) {
        let mut now = Matrix3x2::identity();
        let shift = Matrix3x2 {
            m31: x,
            m32: y,
            ..Matrix3x2::identity()
        };
        // SAFETY: `now` is valid for writing, and both matrices outlive the
        // calls.
        unsafe {
            self.target.GetTransform(&mut now);
            self.target.SetTransform(&(shift * now));
        }
    }

    fn reset(&self) {
        // SAFETY: the matrix outlives the call.
        unsafe { self.target.SetTransform(&Matrix3x2::identity()) };
    }

    fn brush(&self, colour: Rgb, strength: f32) -> Result<ID2D1SolidColorBrush> {
        // SAFETY: the colour outlives the call.
        unsafe {
            self.target
                .CreateSolidColorBrush(&paint(colour, strength), None)
        }
    }

    fn fill(&self, shape: &ID2D1PathGeometry, colour: Rgb, strength: f32) -> Result<()> {
        let brush = self.brush(colour, strength)?;
        // SAFETY: both belong to this target, between BeginDraw and EndDraw.
        unsafe { self.target.FillGeometry(shape, &brush, None) };
        Ok(())
    }

    fn stroke(
        &self,
        shape: &ID2D1PathGeometry,
        colour: Rgb,
        width: f32,
        strength: f32,
    ) -> Result<()> {
        let brush = self.brush(colour, strength)?;
        // SAFETY: as for `fill`.
        unsafe {
            self.target.DrawGeometry(shape, &brush, width, &self.round);
        }
        Ok(())
    }

    fn circle(&self, middle: Vector2, radius: f32, colour: Rgb, strength: f32) -> Result<()> {
        self.block(middle, radius, radius, radius, colour, strength)
    }

    /// A rectangle with round corners, given by its middle and half its size.
    fn block(
        &self,
        middle: Vector2,
        half_width: f32,
        half_height: f32,
        corner: f32,
        colour: Rgb,
        strength: f32,
    ) -> Result<()> {
        let brush = self.brush(colour, strength)?;
        let block = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: middle.x - half_width,
                top: middle.y - half_height,
                right: middle.x + half_width,
                bottom: middle.y + half_height,
            },
            radiusX: corner,
            radiusY: corner,
        };
        // SAFETY: as for `fill`.
        unsafe { self.target.FillRoundedRectangle(&block, &brush) };
        Ok(())
    }

    fn font(&self, size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        // SAFETY: the names are constant strings.
        unsafe {
            let font = self.letters.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(font)
        }
    }

    fn width(&self, text: &str, font: &IDWriteTextFormat) -> Result<f32> {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = DWRITE_TEXT_METRICS::default();
        // SAFETY: the text outlives the calls and `size` is valid for writing.
        unsafe {
            self.letters
                .CreateTextLayout(&text, font, 10_000.0, 100.0)?
                .GetMetrics(&mut size)?;
        }
        Ok(size.widthIncludingTrailingWhitespace)
    }

    /// One line of text. `middle` is its height on the screen.
    fn text(
        &self,
        text: &str,
        font: &IDWriteTextFormat,
        left: f32,
        middle: f32,
        width: f32,
        colour: Rgb,
    ) -> Result<()> {
        let text: Vec<u16> = text.encode_utf16().collect();
        let brush = self.brush(colour, 1.0)?;
        let area = D2D_RECT_F {
            left,
            top: middle - 50.0,
            right: left + width + 2.0,
            bottom: middle + 50.0,
        };
        // SAFETY: the text and the area outlive the call.
        unsafe {
            self.target.DrawText(
                &text,
                font,
                &area,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    fn centred(&self, text: &str, size: f32, middle: Vector2, colour: Rgb) -> Result<()> {
        let font = self.font(size, DWRITE_FONT_WEIGHT_BOLD)?;
        let width = self.width(text, &font)?;
        let left = middle.x - width / 2.0;
        self.text(text, &font, left, middle.y, width, colour)
    }
}

fn blink(seconds: f32) -> bool {
    seconds.rem_euclid(1.0) < 0.7
}

fn ease_out(part: f32) -> f32 {
    1.0 - (1.0 - part).powi(2)
}

fn at(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

fn paint(colour: Rgb, strength: f32) -> D2D1_COLOR_F {
    let [r, g, b] = colour;
    D2D1_COLOR_F {
        r,
        g,
        b,
        a: strength,
    }
}

fn stop(position: f32, colour: Rgb, strength: f32) -> D2D1_GRADIENT_STOP {
    D2D1_GRADIENT_STOP {
        position,
        color: paint(colour, strength),
    }
}

/// Makes something bigger and turns it, around a point that stays in place.
fn around(middle: Vector2, size: f32, degrees: f32) -> Matrix3x2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (a, b) = (cos * size, sin * size);
    Matrix3x2 {
        m11: a,
        m12: b,
        m21: -b,
        m22: a,
        m31: middle.x - middle.x * a + middle.y * b,
        m32: middle.y - middle.x * b - middle.y * a,
    }
}

fn shape(
    factory: &ID2D1Factory,
    draw: impl FnOnce(&ID2D1GeometrySink),
) -> Result<ID2D1PathGeometry> {
    // SAFETY: the sink is closed before the shape is used.
    unsafe {
        let shape = factory.CreatePathGeometry()?;
        let sink = shape.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        draw(&sink);
        sink.Close()?;
        Ok(shape)
    }
}

fn polygon(factory: &ID2D1Factory, points: &[Vector2]) -> Result<ID2D1PathGeometry> {
    shape(factory, |sink| {
        if let Some((first, rest)) = points.split_first() {
            // SAFETY: the figure is ended before the sink is closed.
            unsafe {
                sink.BeginFigure(*first, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(rest);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
        }
    })
}

fn cloud(sink: &ID2D1GeometrySink) {
    // SAFETY: the figure is ended before the sink is closed.
    unsafe {
        sink.BeginFigure(at(-5.0, 31.0), D2D1_FIGURE_BEGIN_FILLED);
        for (x, y, radius) in [
            (-8.0, 8.0, 12.0),
            (20.0, -3.0, 15.5),
            (38.0, 9.0, 12.0),
            (35.0, 31.0, 11.5),
        ] {
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: at(x, y),
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    }
}

/// The bar that shows where text goes.
fn beam(sink: &ID2D1GeometrySink) {
    let turn = |middle: Vector2, end: Vector2| D2D1_QUADRATIC_BEZIER_SEGMENT {
        point1: middle,
        point2: end,
    };
    // SAFETY: each figure is ended before the next one and before closing.
    unsafe {
        sink.BeginFigure(at(-5.0, -13.0), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddQuadraticBezier(&turn(at(0.0, -13.0), at(0.0, -9.0)));
        sink.AddLine(at(0.0, 9.0));
        sink.AddQuadraticBezier(&turn(at(0.0, 13.0), at(-5.0, 13.0)));
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        for y in [-1.0, 1.0] {
            sink.BeginFigure(at(5.0, 13.0 * y), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddQuadraticBezier(&turn(at(0.0, 13.0 * y), at(0.0, 9.0 * y)));
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOODS: [Mood; 7] = [
        Mood::Ready,
        Mood::Thinking,
        Mood::Working,
        Mood::Typing,
        Mood::Speaking,
        Mood::Waiting,
        Mood::Stopped,
    ];

    /// Pictures side by side, for a person to look at. Half of it is dark.
    pub(super) struct Sheet {
        pixels: Vec<[u8; 4]>,
        width: usize,
        height: usize,
    }

    impl Sheet {
        pub(super) fn new(width: usize, height: usize) -> Self {
            let light = vec![[247, 246, 243, 255]; width * (height / 2)];
            let dark = vec![[39, 32, 20, 255]; width * (height - height / 2)];
            Self {
                pixels: [light, dark].concat(),
                width,
                height,
            }
        }

        pub(super) fn put(&mut self, pixels: &[[u8; 4]], wide: usize, x: usize, y: usize) {
            for (i, pixel) in pixels.iter().enumerate() {
                let under = &mut self.pixels[(y + i / wide) * self.width + x + i % wide];
                for (to, from) in under.iter_mut().zip(pixel) {
                    let rest = u32::from(*to) * (255 - u32::from(pixel[3])) / 255;
                    *to = from.saturating_add(rest as u8);
                }
            }
        }

        /// A BMP file: a fixed header and then the pixels.
        pub(super) fn save(&self, file: &str) {
            let size = (self.width * self.height * 4) as u32;
            let mut bytes = b"BM".to_vec();
            for number in [54 + size, 0, 54, 40, self.width as u32] {
                bytes.extend(number.to_le_bytes());
            }
            bytes.extend((-(self.height as i32)).to_le_bytes());
            bytes.extend([1, 0, 32, 0]);
            for number in [0, size, 0, 0, 0, 0] {
                bytes.extend(u32::to_le_bytes(number));
            }
            bytes.extend(self.pixels.concat());
            std::fs::write(file, bytes).expect("a file");
        }
    }

    fn painter() -> Painter {
        Painter::new(Colour::Sky, false).expect("Direct2D")
    }

    fn cloud(painter: &Painter, mood: Mood, scale: f32) -> Vec<[u8; 4]> {
        let (width, height) = cloud_size(scale);
        let canvas = Canvas::new(width, height).expect("memory");
        painter
            .cloud(&canvas, 0, mood, 0.4, scale)
            .expect("a picture");
        canvas.pixels(width, height)
    }

    fn pointer(mood: Mood) -> PointerView {
        PointerView {
            mood,
            tip: Point { x: 50.0, y: 50.0 },
            lean: 0.0,
            is_pressed: false,
            tail: Vec::new(),
            puff: None,
        }
    }

    #[test]
    fn each_mood_has_its_own_picture() {
        let painter = painter();
        // Ready and Working share the dart, but only one of them moves.
        let pictures: Vec<_> = MOODS
            .iter()
            .filter(|mood| **mood != Mood::Working)
            .map(|mood| cloud(&painter, *mood, 1.0))
            .collect();
        for (i, picture) in pictures.iter().enumerate() {
            assert!(!pictures[..i].contains(picture), "{:?}", MOODS[i]);
        }
    }

    #[test]
    fn the_corners_are_transparent_and_the_cloud_is_not() {
        for scale in [1.0, 1.25, 2.0] {
            let pixels = cloud(&painter(), Mood::Working, scale);
            let (width, height) = cloud_size(scale);
            let pixel = |x: i32, y: i32| pixels[(y * width + x) as usize];
            assert_eq!(pixel(0, 0), [0; 4]);
            assert_eq!(pixel(width - 1, height - 1), [0; 4]);
            let [blue, _, red, opacity] = pixel(width / 2, (48.0 * scale) as i32);
            assert_eq!(opacity, 255);
            assert!(blue > red, "a blue cloud, not {blue} and {red}");
        }
    }

    #[test]
    fn the_cloud_starts_again_without_a_jump() {
        let painter = painter();
        let (width, height) = cloud_size(1.0);
        let canvas = Canvas::new(width, height).expect("memory");
        for mood in MOODS {
            let [first, last] = [0.25, 0.25 + CLOUD_LOOP].map(|seconds| {
                painter
                    .cloud(&canvas, 0, mood, seconds, 1.0)
                    .expect("a picture");
                canvas.pixels(width, height)
            });
            let is_close = |(a, b): (&[u8; 4], &[u8; 4])| (0..4).all(|i| a[i].abs_diff(b[i]) <= 3);
            assert!(first.iter().zip(&last).all(is_close), "{mood:?}");
        }
    }

    #[test]
    fn a_long_label_is_cut_and_stays_on_one_line() {
        let painter = painter();
        let long = "Opening a file with a very long name\r\nand a second line ".repeat(9);
        let plan = painter
            .plan_dock(Mood::Working, &long, 1.0)
            .expect("a plan");
        assert!(plan.label_width <= LABEL_LIMIT);
        assert!(plan.label.ends_with('…') && !plan.label.contains('\n'));
        assert!(plan.label.chars().count() > 20, "{}", plan.label);
    }

    #[test]
    fn only_a_busy_agent_has_a_stop_button() {
        let painter = painter();
        for mood in MOODS {
            let plan = painter.plan_dock(mood, "Label", 1.0).expect("a plan");
            assert_eq!(plan.button.is_some(), mood.is_busy(), "{mood:?}");
            if let Some(button) = plan.button {
                assert!(button.x + BUTTON / 2.0 < plan.width as f32);
            }
        }
    }

    #[test]
    fn the_pointer_disappears_when_stopped() {
        let painter = painter();
        let mut canvas = Canvas::new(1, 1).expect("memory");
        for mood in MOODS {
            let view = pointer(mood);
            painter
                .pointer(&mut canvas, &view, 0.1, 1.0)
                .expect("a picture");
            let [left, top, right, bottom] = view.area(1.0);
            let pixels = canvas.pixels(right - left, bottom - top);
            let is_empty = pixels.iter().all(|pixel| *pixel == [0; 4]);
            assert_eq!(is_empty, mood == Mood::Stopped, "{mood:?}");
        }
    }

    /// Set SKYMITT_PICTURES to a file name to look at everything at once.
    #[test]
    fn pictures_for_a_person_to_check() {
        let Ok(file) = std::env::var("SKYMITT_PICTURES") else {
            return;
        };
        let height = 720;
        let mut sheet = Sheet::new(1000, height);
        for (half, is_dark) in [(0, false), (height / 2, true)] {
            let painter = Painter::new(Colour::Sky, is_dark).expect("Direct2D");
            let mut canvas = Canvas::new(1, 1).expect("memory");
            for (i, mood) in MOODS.into_iter().enumerate() {
                let (x, y) = (8 + i % 4 * 245, half + 4 + i / 4 * 108);
                let plan = painter
                    .plan_dock(mood, &format!("{mood:?}"), 1.0)
                    .expect("a plan");
                let (wide, high) = (plan.width, plan.height - plan.label_top);
                let side = (wide - cloud_size(1.0).0) as usize / 2;
                sheet.put(
                    &cloud(&painter, mood, 1.0),
                    cloud_size(1.0).0 as usize,
                    x + side,
                    y,
                );
                painter
                    .label(&mut canvas, &plan, mood, 1.0)
                    .expect("a picture");
                sheet.put(
                    &canvas.pixels(wide, high),
                    wide as usize,
                    x,
                    y + plan.label_top as usize,
                );
            }
            let mut views: Vec<_> = [Mood::Working, Mood::Typing, Mood::Waiting]
                .map(pointer)
                .into();
            let mut flying = pointer(Mood::Working);
            flying.tail = (1..=9)
                .map(|i| Dot {
                    place: Point {
                        x: 50.0 + (10 - i) as f32 * 14.0,
                        y: 50.0 + ((10 - i) as f32).powi(2) * 0.6,
                    },
                    strength: i as f32 / 9.0,
                })
                .collect();
            flying.lean = -16.0;
            let mut clicking = pointer(Mood::Working);
            clicking.puff = Some(0.4);
            clicking.is_pressed = true;
            views.extend([flying, clicking]);
            for (i, view) in views.iter().enumerate() {
                painter
                    .pointer(&mut canvas, view, 0.1, 1.0)
                    .expect("a picture");
                let [left, top, right, bottom] = view.area(1.0);
                let pixels = canvas.pixels(right - left, bottom - top);
                let x = [10, 110, 210, 320, 600][i];
                sheet.put(&pixels, (right - left) as usize, x, half + 212);
            }
        }
        sheet.save(&file);
    }
}
