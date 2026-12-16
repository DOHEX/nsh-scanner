//! [`Decoder`]: reads the codes in an image, with rxing.

use std::{
    collections::HashSet,
    fmt,
    panic::{self, AssertUnwindSafe},
};

use nsh_core::prelude::*;
use rxing::{
    BinaryBitmap, DecodeHints, Luma8Source, MultiUseMultiFormatReader, RXingResult,
    RXingResultMetadataType, RXingResultMetadataValue, common::HybridBinarizer,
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
    /// time on every image, and none finds nothing. A format whose Cargo
    /// feature is off ([`BarcodeFormat::is_enabled`]) finds nothing either.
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

impl DecoderOptions {
    /// These options, looking for `formats` instead.
    pub fn with_formats(mut self, formats: impl IntoIterator<Item = BarcodeFormat>) -> Self {
        self.formats = formats.into_iter().collect();
        self
    }

    /// These options, looking as hard as `effort` says.
    pub fn with_effort(mut self, effort: Effort) -> Self {
        self.effort = effort;
        self
    }

    /// These options, reading `region` of the upright image only.
    pub fn with_region(mut self, region: Region) -> Self {
        self.region = region;
        self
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
    /// Where the reader found the code: the four corners of a 2D code,
    /// clockwise from the one nearest the top-left, whichever way the code
    /// is turned; the two ends of the line it read across a linear code.
    pub points: Vec<Point>,
}

#[cfg(any(target_os = "android", target_os = "ios", test))]
impl DetectedBarcode {
    /// The code with its points moved by `place` (from a frame's pixels to
    /// its view's points, turned perhaps), a 2D code's corners in their
    /// order again, and its bounding box around them.
    pub(crate) fn placed(mut self, place: impl Fn(Point) -> Point) -> Self {
        for point in &mut self.points {
            *point = place(*point);
        }
        // A turn moves which corner is nearest the top-left.
        if !self.format.is_linear() && self.points.len() == 4 {
            clockwise(&mut self.points);
        }
        self.bounding_box = Rect::around(&self.points);
        self
    }
}

/// Why a [`Decoder`] read no codes in an image it could have read
/// ([`Decoder::try_decode`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecodeError {
    /// The reader, a port of Java's ZXing, panicked on the image.
    ReaderPanicked,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReaderPanicked => f.write_str("the decoder panicked on an image"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// The most 2D codes read in one image.
const MOST_MATRIX_CODES: usize = 4;

/// Reads the codes in image after image, with the same options: a camera's
/// frames, keeping its buffers from one to the next. In each image it
/// reads one linear code and up to four 2D codes, one after another.
///
/// # Reading a picture
///
/// A decoder reads any image you can turn gray, such as a photo the user
/// picked. Here the [`image`](https://crates.io/crates/image) crate opens
/// it; [`Effort::Thorough`] also reads codes on end and light codes on
/// dark, which a single image is worth. The codes' points are in the
/// picture's pixels. To read pictures from TSX, export a function like
/// this one from your app's own nshm.
///
/// ```
/// use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, DetectedBarcode, Effort, LumaImage};
///
/// fn codes_in(path: &std::path::Path) -> image::ImageResult<Vec<DetectedBarcode>> {
///     let gray = image::open(path)?.to_luma8();
///     let image = LumaImage::new(gray.as_raw(), gray.width(), gray.height())
///         .expect("a gray image has width × height bytes");
///     let options = DecoderOptions::default()
///         .with_formats([BarcodeFormat::QrCode])
///         .with_effort(Effort::Thorough);
///     Ok(Decoder::new(options).decode(&image))
/// }
/// # let photo = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/generated/qr_code.png");
/// # assert_eq!(codes_in(photo.as_ref()).unwrap().len(), 1);
/// ```
pub struct Decoder {
    /// The linear formats asked for: read once, in the image as it is.
    linear: Option<MultiUseMultiFormatReader>,
    /// The 2D formats asked for: each code blanked out once read, so the
    /// next read finds another.
    matrix: Option<MultiUseMultiFormatReader>,
    /// What the readers were made for, to make them anew after a panic.
    options: DecoderOptions,
    /// The upright pixels of the region of the image being read.
    pixels: Vec<u8>,
}

impl Decoder {
    /// A decoder looking for `options`' formats in their region. The
    /// formats this build does not read ([`BarcodeFormat::is_enabled`])
    /// are left out, with a warning in the log naming their features.
    pub fn new(options: DecoderOptions) -> Self {
        let mut off: Vec<_> = options
            .formats
            .iter()
            .filter(|format| !format.is_enabled())
            .map(|format| format!("{} (feature \"{}\")", format.name(), format.feature()))
            .collect();
        off.dedup();
        if !off.is_empty() {
            log::warn!(
                "nsh-scanner: this build reads no {}; turn the feature on to read it",
                off.join(", ")
            );
        }
        let (linear, matrix) = readers(&options);
        Self {
            linear,
            matrix,
            options,
            pixels: Vec::new(),
        }
    }

    /// The codes in `image`'s region once upright; none when it holds no
    /// code it can read. The reader, a port of Java's ZXing, may panic on
    /// an image it did not expect: that image finds none (the panic is
    /// logged), and the decoder reads the next with new readers. A build
    /// with `panic = "abort"` cannot do that: it aborts. To tell such an
    /// image from one without codes, use [`Decoder::try_decode`].
    pub fn decode(&mut self, image: &LumaImage<'_>) -> Vec<DetectedBarcode> {
        self.try_decode(image).unwrap_or_else(|error| {
            log::error!("nsh-scanner: {error}; the decoder starts over");
            Vec::new()
        })
    }

    /// The codes in `image`'s region once upright, as [`Decoder::decode`]
    /// reads them, logging nothing: [`DecodeError::ReaderPanicked`] when
    /// the reader panicked on the image, an empty list when the image
    /// holds no code it can read. After an error the decoder reads the
    /// next image with new readers.
    pub fn try_decode(
        &mut self,
        image: &LumaImage<'_>,
    ) -> Result<Vec<DetectedBarcode>, DecodeError> {
        if self.matrix.is_none() && self.linear.is_none() {
            return Ok(Vec::new());
        }
        let Some(window) = Window::of(image, self.options.region) else {
            return Ok(Vec::new());
        };
        let mut pixels = std::mem::take(&mut self.pixels);
        window.copy(image, &mut pixels);
        let codes = self.try_window(&mut pixels, window);
        self.pixels = pixels;
        codes
    }

    /// The codes in `pixels`, a window's copy ([`Window::copy`]), placed in
    /// the whole upright image; the codes read are blanked out in
    /// `pixels`. The decoder's own region is not read: the window was cut
    /// before. A panic of the reader finds none, and is logged, as
    /// [`Decoder::decode`] says.
    #[cfg(any(target_os = "android", target_os = "ios", test))]
    pub(crate) fn decode_window(
        &mut self,
        pixels: &mut [u8],
        window: Window,
    ) -> Vec<DetectedBarcode> {
        self.try_window(pixels, window).unwrap_or_else(|error| {
            log::error!("nsh-scanner: {error}; the decoder starts over");
            Vec::new()
        })
    }

    /// [`Decoder::decode_window`], telling a panic of the reader rather
    /// than logging it.
    fn try_window(
        &mut self,
        pixels: &mut [u8],
        window: Window,
    ) -> Result<Vec<DetectedBarcode>, DecodeError> {
        panic::catch_unwind(AssertUnwindSafe(|| self.read_window(pixels, window))).map_err(|_| {
            (self.linear, self.matrix) = readers(&self.options);
            DecodeError::ReaderPanicked
        })
    }

    /// [`Decoder::decode_window`], letting the reader's panics through.
    fn read_window(&mut self, pixels: &mut [u8], window: Window) -> Vec<DetectedBarcode> {
        let mut codes = Vec::new();
        // First, in the pixels as they are: a linear code is read along
        // rows, each with its own threshold, which a blanked patch would
        // move.
        if let Some(reader) = &mut self.linear
            && let Some(result) = read(reader, pixels, window)
        {
            codes.extend(detected(&result, &points_of(&result, window), window));
        }
        if let Some(reader) = &mut self.matrix {
            for _ in 0..MOST_MATRIX_CODES {
                let Some(result) = read(reader, pixels, window) else {
                    break;
                };
                let points = points_of(&result, window);
                codes.extend(detected(&result, &points, window));
                if !blank(pixels, window, &points) {
                    break;
                }
            }
        }
        codes
    }
}

/// The readers of `options`' linear formats and of its 2D formats; `None`
/// for a kind it has none of.
fn readers(
    options: &DecoderOptions,
) -> (
    Option<MultiUseMultiFormatReader>,
    Option<MultiUseMultiFormatReader>,
) {
    let thorough = options.effort == Effort::Thorough;
    let (linear, matrix): (Vec<_>, Vec<_>) = options
        .formats
        .iter()
        .filter(|format| format.is_enabled())
        .partition(|format| format.is_linear());
    (reader(&linear, thorough), reader(&matrix, thorough))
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
/// gray, with a margin for modules the points fall short of, so the next
/// read finds another code and the thresholds around it stay as they
/// were. False when there are no points to blank.
fn blank(pixels: &mut [u8], window: Window, points: &[Point]) -> bool {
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

/// Where rxing found `result` in `window`'s pixels: a 2D code's four
/// corners, clockwise from the one nearest the top-left (a PDF417 code's
/// first four; the others are inside it), a linear code's two ends.
fn points_of(result: &RXingResult, window: Window) -> Vec<Point> {
    let format = result.getBarcodeFormat();
    // rxing's PDF417 detector turns the pixels counterclockwise until it
    // finds the code, and gives the points in the turned pixels.
    let turn = match result
        .getRXingResultMetadata()
        .get(&RXingResultMetadataType::ORIENTATION)
    {
        Some(RXingResultMetadataValue::Orientation(turn))
            if *format == rxing::BarcodeFormat::PDF_417 =>
        {
            turn.rem_euclid(360)
        }
        _ => 0,
    };
    let (last_x, last_y) = (window.width as f32 - 1.0, window.height as f32 - 1.0);
    let mut points: Vec<Point> = result
        .getPoints()
        .iter()
        .map(|point| {
            let (x, y) = (point.x, point.y);
            match turn {
                90 => Point::new(last_x - y, x),
                180 => Point::new(last_x - x, last_y - y),
                270 => Point::new(y, last_y - x),
                _ => Point::new(x, y),
            }
        })
        .collect();
    let linear = BarcodeFormat::from_rxing(format).is_none_or(BarcodeFormat::is_linear);
    if !linear && points.len() >= 4 {
        points.truncate(4);
        clockwise(&mut points);
    }
    points
}

/// Orders the corners of a 2D code clockwise around their middle, from
/// the one nearest the top-left: rxing gives them in an order of each
/// format's own.
fn clockwise(corners: &mut [Point]) {
    let n = corners.len() as f32;
    let (x, y) = corners
        .iter()
        .fold((0.0, 0.0), |(x, y), p| (x + p.x / n, y + p.y / n));
    // With y down, the angle grows clockwise.
    let angle = |p: &Point| (p.y - y).atan2(p.x - x);
    corners.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
    let first = corners
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (a.x + a.y).total_cmp(&(b.x + b.y)))
        .map_or(0, |(i, _)| i);
    corners.rotate_left(first);
}

/// What rxing read in `window`, found at `points` of its pixels, placed in
/// the whole upright image; `None` for a format this crate does not offer.
fn detected(result: &RXingResult, points: &[Point], window: Window) -> Option<DetectedBarcode> {
    let format = BarcodeFormat::from_rxing(result.getBarcodeFormat())?;
    let points: Vec<Point> = points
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
