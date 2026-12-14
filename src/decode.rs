//! [`Decoder`]: reads the codes in an image, with rxing.

use std::collections::HashSet;

use nsh_core::prelude::*;
use rxing::{
    BinaryBitmap, DecodeHints, Luma8Source, MultiUseMultiFormatReader, RXingResult,
    common::HybridBinarizer,
};

use crate::{
    format::BarcodeFormat,
    geometry::{Point, Rect, Region, Window},
    image::LumaImage,
};

/// How hard a decode looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Effort {
    /// Quickly, for a camera's frames, where a code one frame misses is
    /// read in the next: linear codes only across the upright image, dark
    /// codes on light only.
    #[default]
    Fast,
    /// Thoroughly, for a single image: also linear codes standing on
    /// end, and light codes on dark.
    Thorough,
}

/// What a [`Decoder`] looks for, and where.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DecoderOptions {
    /// The formats to look for; QR codes only by default. Each one costs
    /// time on every image, and none finds nothing.
    pub formats: Vec<BarcodeFormat>,
    /// How hard to look; [`Effort::Fast`] by default.
    pub effort: Effort,
    /// The part of the upright image to read; the whole image by default.
    /// Fewer pixels read faster.
    pub region: Region,
}

impl Default for DecoderOptions {
    fn default() -> Self {
        Self {
            formats: vec![BarcodeFormat::QrCode],
            effort: Effort::Fast,
            region: Region::WHOLE,
        }
    }
}

/// A code found: in an image, placed in the pixels of the upright image;
/// in a camera's view, placed in the view's points.
#[derive(Debug, Clone, PartialEq, Default, JsObject)]
#[non_exhaustive]
pub struct DetectedBarcode {
    /// The text the code holds.
    pub raw_value: String,
    /// The code's format.
    pub format: BarcodeFormat,
    /// The smallest rectangle holding `points`; for a linear code, a
    /// line's width only.
    pub bounding_box: Rect,
    /// Where the reader found the code: the corners of a 2D code, the two
    /// ends of the line it read across a linear code.
    pub points: Vec<Point>,
}

#[cfg(any(target_os = "android", test))]
impl DetectedBarcode {
    /// The code with its points moved by `place` (from a frame's pixels to
    /// its view's points), and its bounding box around them.
    pub(crate) fn placed(mut self, place: impl Fn(Point) -> Point) -> Self {
        for point in &mut self.points {
            *point = place(*point);
        }
        self.bounding_box = Rect::around(&self.points);
        self
    }
}

/// The most 2D codes read in one image.
const MOST_MATRIX_CODES: usize = 4;

/// Reads the codes in image after image, with the same options: a camera's
/// frames, keeping its buffers from one to the next. In each image it
/// reads one linear code and up to four 2D codes, one after another.
pub struct Decoder {
    /// The linear formats asked for: read once, in the image as it is.
    linear: Option<MultiUseMultiFormatReader>,
    /// The 2D formats asked for: each code blanked out once read, so the
    /// next read finds another.
    matrix: Option<MultiUseMultiFormatReader>,
    region: Region,
    /// The upright pixels of the region of the image being read.
    pixels: Vec<u8>,
}

impl Decoder {
    /// A decoder looking for `options`' formats in their region.
    pub fn new(options: DecoderOptions) -> Self {
        let thorough = options.effort == Effort::Thorough;
        let (linear, matrix): (Vec<_>, Vec<_>) = options
            .formats
            .iter()
            .partition(|format| format.is_linear());
        Self {
            linear: reader(&linear, thorough),
            matrix: reader(&matrix, thorough),
            region: options.region,
            pixels: Vec::new(),
        }
    }

    /// The codes in `image`'s region once upright; none when it holds no
    /// code it can read.
    pub fn decode(&mut self, image: &LumaImage<'_>) -> Vec<DetectedBarcode> {
        if self.matrix.is_none() && self.linear.is_none() {
            return Vec::new();
        }
        let Some(window) = Window::of(image, self.region) else {
            return Vec::new();
        };
        let mut pixels = std::mem::take(&mut self.pixels);
        window.copy(image, &mut pixels);
        let codes = self.decode_window(&mut pixels, window);
        self.pixels = pixels;
        codes
    }

    /// The codes in `pixels`, a window's copy ([`Window::copy`]), placed in
    /// the whole upright image; the codes read are blanked out in
    /// `pixels`. The decoder's own region is not read: the window was cut
    /// before.
    pub(crate) fn decode_window(
        &mut self,
        pixels: &mut [u8],
        window: Window,
    ) -> Vec<DetectedBarcode> {
        let mut codes = Vec::new();
        // First, in the pixels as they are: a linear code is read along
        // rows, each with its own threshold, which a blanked patch would
        // move.
        if let Some(reader) = &mut self.linear {
            codes.extend(read(reader, pixels, window).and_then(|result| detected(&result, window)));
        }
        if let Some(reader) = &mut self.matrix {
            for _ in 0..MOST_MATRIX_CODES {
                let Some(result) = read(reader, pixels, window) else {
                    break;
                };
                codes.extend(detected(&result, window));
                if !blank(pixels, window, result.getPoints()) {
                    break;
                }
            }
        }
        codes
    }
}

/// A reader of `formats`; `None` for none.
fn reader(formats: &[&BarcodeFormat], thorough: bool) -> Option<MultiUseMultiFormatReader> {
    if formats.is_empty() {
        return None;
    }
    let hints = DecodeHints {
        PossibleFormats: Some(
            formats
                .iter()
                .map(|format| format.to_rxing())
                .collect::<HashSet<_>>(),
        ),
        TryHarder: Some(thorough),
        AlsoInverted: Some(thorough),
        ..DecodeHints::default()
    };
    let mut reader = MultiUseMultiFormatReader::default();
    reader.set_hints(&hints);
    Some(reader)
}

/// The code `reader` reads in `pixels`; `None` when there is none it can
/// read.
fn read(
    reader: &mut MultiUseMultiFormatReader,
    pixels: &[u8],
    window: Window,
) -> Option<RXingResult> {
    let source = Luma8Source::new_with_slice(pixels, window.width, window.height)
        .expect("the window's pixels are width × height bytes");
    let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
    // An error is a code not found, or one found that does not read: either
    // way none here.
    reader.decode_with_state(&mut bitmap).ok()
}

/// Paints the code at `points` (the window's pixels) with its own mean
/// gray, with a margin for the modules beyond the points the reader gives
/// (a QR code's finder centers), so the next read finds another code and
/// the thresholds around it stay as they were. False when there are no
/// points to blank.
fn blank(pixels: &mut [u8], window: Window, points: &[rxing::Point]) -> bool {
    let Some(first) = points.first() else {
        return false;
    };
    let (mut left, mut top, mut right, mut bottom) = (first.x, first.y, first.x, first.y);
    for point in &points[1..] {
        left = left.min(point.x);
        top = top.min(point.y);
        right = right.max(point.x);
        bottom = bottom.max(point.y);
    }
    let margin = ((right - left).max(bottom - top) * 0.15).max(8.0);
    let (width, height) = (window.width as usize, window.height as usize);
    let clamp = |at: f32, size: usize| (at.max(0.0) as usize).min(size);
    let (left, right) = (
        clamp(left - margin, width),
        clamp(right + margin + 1.0, width),
    );
    let (top, bottom) = (
        clamp(top - margin, height),
        clamp(bottom + margin + 1.0, height),
    );
    if left >= right || top >= bottom {
        return false;
    }
    let rows = || pixels.chunks_exact(width).take(bottom).skip(top);
    let sum: u64 = rows()
        .flat_map(|row| &row[left..right])
        .map(|&p| u64::from(p))
        .sum();
    let mean = (sum / ((right - left) * (bottom - top)) as u64) as u8;
    for row in pixels.chunks_exact_mut(width).take(bottom).skip(top) {
        row[left..right].fill(mean);
    }
    true
}

/// What rxing read in `window`, placed in the whole upright image; `None`
/// for a format this crate does not offer.
fn detected(result: &RXingResult, window: Window) -> Option<DetectedBarcode> {
    let format = BarcodeFormat::from_rxing(result.getBarcodeFormat())?;
    let points: Vec<Point> = result
        .getPoints()
        .iter()
        .map(|point| window.to_image(point.x, point.y))
        .collect();
    Some(DetectedBarcode {
        raw_value: result.getText().to_owned(),
        format,
        bounding_box: Rect::around(&points),
        points,
    })
}
