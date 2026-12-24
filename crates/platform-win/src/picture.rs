//! A picture of the window in use, for an AI that has to see it.

use std::ffi::c_void;
use std::ptr;

use skymitt_core::{ScreenRect, UiSnapshot, View};
use windows::Win32::Foundation::{E_FAIL, HGLOBAL};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GdiFlush, GetDC, HALFTONE, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY,
    SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::core::Result;

use crate::overlay::DpiAware;
use crate::reader::{ReadError, UiReader};
use crate::uia::Com;
use crate::window;

/// AI services make larger pictures smaller anyway.
const LONGEST_SIDE: u32 = 1400;
/// A small part of a window is shown so many times larger.
const ENLARGED: u32 = 3;
/// The grid for comparing two pictures.
const GRID: usize = 48;
/// How much a part of the grid must change, of 255. Less is noise.
const NOTICEABLE: u8 = 12;

/// More places than this are shown to the AI as one.
const PLACES: usize = 4;

/// A part of a picture, in its pixels, from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

/// Never write one to a disk or a log.
pub struct Picture {
    pub view: View,
    /// In pixels. The view may count in another way.
    width: u32,
    height: u32,
    /// Blue, green, red and one unused byte for each pixel, from the top left.
    pixels: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture([private], {:?})", self.view)
    }
}

impl UiReader {
    /// Takes a picture of the window that `seen` describes. It must be in front.
    /// `hidden` is painted over, such as password fields. Our own windows are
    /// never in it. With `part`, only this part of the screen is shown, larger.
    pub fn picture(
        &self,
        seen: &UiSnapshot,
        hidden: &[ScreenRect],
        part: Option<ScreenRect>,
    ) -> std::result::Result<Picture, ReadError> {
        let (id, info) = (seen.id, seen.window.clone());
        let area = self
            .ask(move |session, _| {
                let latest = session.latest.as_ref().filter(|latest| latest.id == id)?;
                (window::is_unchanged(latest.window, latest.process, &info)
                    && window::is_in_front(latest.window))
                .then(|| window::visible_area(latest.window))?
            })
            .ok()
            .flatten()
            .ok_or(ReadError::NotInFront)?;
        let mut picture = Picture::take(seen, area, part).map_err(|_| ReadError::Failed)?;
        for field in hidden {
            picture.paint_over(*field);
        }
        Ok(picture)
    }
}

impl Picture {
    fn take(seen: &UiSnapshot, window: ScreenRect, part: Option<ScreenRect>) -> Result<Self> {
        // The window may have become smaller, and what is behind it is private.
        let area = part.map_or(window, |part| part.within(window));
        let longest = area.width.max(area.height);
        if area.width == 0 || area.height == 0 {
            return Err(E_FAIL.into());
        }
        let enlarged = longest.saturating_mul(part.map_or(1, |_| ENLARGED));
        let target = u64::from(enlarged.min(LONGEST_SIDE));
        let size = |side: u32| (u64::from(side) * target / u64::from(longest)).max(1) as u32;
        let (width, height) = (size(area.width), size(area.height));
        Ok(Self {
            view: View {
                app: seen.window.app.clone(),
                area,
                width,
                height,
            },
            width,
            height,
            pixels: copy_screen(area, width, height)?,
        })
    }

    /// Counts places from 0 to `places` on both sides, as some models do for
    /// every picture, whatever its size is.
    pub fn count_to(&mut self, places: u32) {
        (self.view.width, self.view.height) = (places, places);
    }

    fn paint_over(&mut self, field: ScreenRect) {
        let area = self.view.area;
        let (width, height) = (&self.width, &self.height);
        // One pixel more on each side, because of rounding.
        let span = |from: i32, length: u32, start: i32, real: u32, size: u32| {
            let place = |at: i64| (at * i64::from(size)).div_euclid(i64::from(real.max(1)));
            let from = i64::from(from) - i64::from(start);
            let limit = |at: i64| at.clamp(0, i64::from(size)) as usize;
            limit(place(from) - 1)..limit(place(from + i64::from(length)) + 2)
        };
        let columns = span(field.left, field.width, area.left, area.width, *width);
        let rows = span(field.top, field.height, area.top, area.height, *height);
        let row_length = *width as usize * 4;
        for row in rows {
            self.pixels[row * row_length..][columns.start * 4..columns.end * 4].fill(0);
        }
    }

    /// Whether something that a person would notice is different.
    pub fn differs_from(&self, other: &Self) -> bool {
        self.changes_since(other)
            .is_none_or(|changed| !changed.is_empty())
    }

    /// The parts that are different, or `None` if it is another window or place.
    pub fn changes_since(&self, other: &Self) -> Option<Vec<Part>> {
        if self.view != other.view {
            return None;
        }
        let is_different = |(a, b): (&u8, u8)| a.abs_diff(b) > NOTICEABLE;
        let grid = self.grid();
        let mut open: Vec<bool> = grid.iter().zip(other.grid()).map(is_different).collect();
        // Each box is the first and last column and row of parts that touch.
        let mut boxes: Vec<[usize; 4]> = Vec::new();
        for first in 0..open.len() {
            let mut next = vec![first];
            let mut found: Option<[usize; 4]> = None;
            while let Some(at) = next.pop() {
                if !std::mem::take(&mut open[at]) {
                    continue;
                }
                let (x, y) = (at % GRID, at / GRID);
                let [left, top, right, bottom] = found.unwrap_or([x, y, x, y]);
                found = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
                for y in y.saturating_sub(1)..=(y + 1).min(GRID - 1) {
                    next.extend(
                        (x.saturating_sub(1)..=(x + 1).min(GRID - 1)).map(|x| y * GRID + x),
                    );
                }
            }
            boxes.extend(found);
        }
        if boxes.len() > PLACES {
            let around = |a: [usize; 4], b: [usize; 4]| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            };
            boxes = boxes.into_iter().reduce(around).into_iter().collect();
        }
        let pixel = |part: usize, side: u32| (part * side as usize).div_ceil(GRID) as u32;
        let (width, height) = (self.view.width, self.view.height);
        let part = |[left, top, right, bottom]: [usize; 4]| Part {
            left: pixel(left, width),
            top: pixel(top, height),
            right: pixel(right + 1, width),
            bottom: pixel(bottom + 1, height),
        };
        Some(boxes.into_iter().map(part).collect())
    }

    /// The mean brightness of each part.
    fn grid(&self) -> Vec<u8> {
        let (width, height) = (self.width as usize, self.height as usize);
        let mut sums = vec![(0_u32, 0_u32); GRID * GRID];
        for (y, row) in self.pixels.chunks_exact(width * 4).enumerate() {
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                let part = &mut sums[y * GRID / height * GRID + x * GRID / width];
                part.0 += (u32::from(pixel[0]) + 2 * u32::from(pixel[1]) + u32::from(pixel[2])) / 4;
                part.1 += 1;
            }
        }
        sums.iter()
            .map(|(sum, count)| (sum / (*count).max(1)) as u8)
            .collect()
    }

    pub fn jpeg(&self) -> Result<Vec<u8>> {
        let _com = Com::start()?;
        let (width, height) = (self.width, self.height);
        let small: Vec<u8> = self
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect();
        // SAFETY: COM is ready, and everything passed here outlives its call.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, ptr::null_mut())?;
            let frame = frame.ok_or(E_FAIL)?;
            frame.Initialize(None)?;
            frame.SetSize(width, height)?;
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format)?;
            if format != GUID_WICPixelFormat24bppBGR {
                return Err(E_FAIL.into());
            }
            frame.WritePixels(height, width * 3, &small)?;
            frame.Commit()?;
            encoder.Commit()?;
            read_all(&stream)
        }
    }
}

fn read_all(stream: &IStream) -> Result<Vec<u8>> {
    let mut about = STATSTG::default();
    // SAFETY: `about` and `bytes` are valid for writing.
    unsafe {
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0; about.cbSize as usize];
        let mut read = 0;
        stream
            .Read(
                bytes.as_mut_ptr().cast(),
                bytes.len() as u32,
                Some(&mut read),
            )
            .ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}

/// Gives everything back to Windows at the end.
struct Copy {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
}

impl Drop for Copy {
    fn drop(&mut self) {
        // SAFETY: we got these from Windows, and nothing uses them any more.
        unsafe {
            SelectObject(self.memory, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.memory);
            ReleaseDC(None, self.screen);
        }
    }
}

/// Blue, green, red and one unused byte for each pixel.
pub(crate) fn copy_screen(area: ScreenRect, width: u32, height: u32) -> Result<Vec<u8>> {
    let _aware = DpiAware::new();
    let (wide, high) = (width as i32, height as i32);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: wide,
            // Negative means that the first row is the top one.
            biHeight: -high,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = ptr::null_mut();
    // SAFETY: `info` describes the bitmap, `bits` is valid for writing, and the
    // bitmap has exactly this many bytes and lives until the end.
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .inspect_err(|_| {
                let _ = DeleteDC(memory);
                ReleaseDC(None, screen);
            })?;
        let copy = Copy {
            screen,
            memory,
            bitmap,
            before: SelectObject(memory, bitmap.into()),
        };
        SetStretchBltMode(memory, HALFTONE);
        StretchBlt(
            copy.memory,
            0,
            0,
            wide,
            high,
            Some(copy.screen),
            area.left,
            area.top,
            area.width as i32,
            area.height as i32,
            SRCCOPY,
        )
        .ok()?;
        let _ = GdiFlush();
        let bytes = width as usize * height as usize * 4;
        Ok(std::slice::from_raw_parts(bits.cast::<u8>(), bytes).to_vec())
    }
}

#[cfg(test)]
mod tests {
    use skymitt_core::AppId;

    use super::*;

    fn picture(real: u32, size: u32) -> Picture {
        Picture {
            view: View {
                app: AppId::new("a.exe"),
                area: ScreenRect {
                    left: -100,
                    top: 50,
                    width: real,
                    height: real,
                },
                width: size,
                height: size,
            },
            width: size,
            height: size,
            pixels: vec![200; (size * size * 4) as usize],
        }
    }

    #[test]
    fn a_secret_field_is_painted_over_also_in_a_smaller_picture() {
        for (real, size) in [(400, 400), (800, 400), (1000, 333)] {
            let mut picture = picture(real, size);
            let field = ScreenRect {
                left: 0,
                top: 100,
                width: 90,
                height: 20,
            };
            picture.paint_over(field);
            for y in 0..size {
                for x in 0..size {
                    let place = picture.view.on_screen(x, y).expect("inside");
                    let pixel = picture.pixels[((y * size + x) * 4) as usize];
                    assert!(!field.has(place) || pixel == 0, "{x},{y} can be seen");
                }
            }
            assert!(picture.pixels.contains(&200), "the rest stays");
            // A field that is outside changes nothing and does not fail.
            picture.paint_over(ScreenRect {
                left: 5000,
                top: -5000,
                width: 10,
                height: 10,
            });
        }
    }

    #[test]
    fn it_notices_a_change_but_no_noise() {
        let before = picture(400, 400);
        let mut after = picture(400, 400);
        assert!(!after.differs_from(&before));
        after.pixels[0] = 0;
        assert!(!after.differs_from(&before), "one pixel is noise");
        after.paint_over(ScreenRect {
            left: 0,
            top: 100,
            width: 12,
            height: 12,
        });
        assert!(after.differs_from(&before));
    }

    #[test]
    fn it_says_where_something_changed() {
        let before = picture(480, 480);
        let at = |left: i32, top: i32| ScreenRect {
            left: left - 100,
            top: top + 50,
            width: 26,
            height: 16,
        };
        let changed = |fields: &[ScreenRect]| {
            let mut after = picture(480, 480);
            for field in fields {
                after.paint_over(*field);
            }
            after.changes_since(&before).expect("the same window")
        };
        assert_eq!(changed(&[]), []);
        let part = |left, top, right, bottom| Part {
            left,
            top,
            right,
            bottom,
        };
        assert_eq!(
            changed(&[at(101, 201), at(301, 51)]),
            [part(300, 50, 330, 70), part(100, 200, 130, 220)]
        );
        let many: Vec<_> = (0..6).map(|n| at(n * 60 + 1, 101)).collect();
        assert_eq!(changed(&many), [part(0, 100, 330, 120)]);
        assert!(picture(480, 240).changes_since(&before).is_none());
    }

    #[test]
    fn places_can_be_counted_in_another_way_than_pixels() {
        let (mut before, mut after) = (picture(2000, 480), picture(2000, 480));
        after.paint_over(ScreenRect {
            left: 900,
            top: 550,
            width: 100,
            height: 100,
        });
        let pixels = after.pixels.clone();
        before.count_to(1000);
        after.count_to(1000);
        let place = after.view.on_screen(500, 250).expect("inside");
        assert_eq!((place.x, place.y), (901, 551));
        let changed = after.changes_since(&before).expect("the same window");
        let [part] = changed[..] else {
            panic!("{changed:?}")
        };
        assert!((479..=500).contains(&part.left) && (550..=563).contains(&part.right));
        assert_eq!(after.pixels, pixels, "the picture itself stays");
        assert!(after.jpeg().is_ok());
    }

    #[test]
    fn it_makes_a_jpeg() {
        let jpeg = picture(300, 300).jpeg().expect("a jpeg");
        assert_eq!(jpeg[..3], [0xff, 0xd8, 0xff]);
    }
}
