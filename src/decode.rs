//! [`Decoder`]: reads the codes in an image, with rxing.

use std::{
    collections::HashSet,
    fmt,
    panic::{self, AssertUnwindSafe},
};

use nsh_core::prelude::*;
#[cfg(any(feature = "qr", feature = "2d"))]
use rxing::Reader;
use rxing::{
    Binarizer, BinaryBitmap, DecodeHints, Luma8Source, MultiUseMultiFormatReader, RXingResult,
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
    /// The text the code holds. A GS1 code's (`gs1`) ends each field of
    /// varying length that another follows with a GS character
    /// (`"\u{1d}"`).
    pub raw_value: String,
    /// The bytes the code holds, as they were encoded: for content that is
    /// no text (a key, compressed data), or text in a character set of its
    /// own. A code without a character set (ECI) reads in `raw_value` one
    /// character for each byte, except a QR code's text in UTF-8 or
    /// Shift_JIS; `bytes` is what it holds either way. The README's "Limits"
    /// tells where they may differ.
    pub bytes: Vec<u8>,
    /// The code's format.
    pub format: BarcodeFormat,
    /// Whether the code holds GS1 data (product, batch, expiry: GS1-128,
    /// GS1 QR codes and GS1 Data Matrix): application identifiers, each
    /// followed by its data, in `raw_value`. The same text without GS1 is
    /// an ordinary code.
    pub gs1: bool,
    /// The code's place among the codes that hold one content together
    /// (QR codes' Structured Append); none for a code alone.
    pub sequence: Option<Sequence>,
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

/// A code's place among the codes that hold one content together, as QR
/// codes' Structured Append tells it: join the `bytes` of the codes of a
/// `total` with the same `parity`, in the order of their `index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, JsObject)]
#[non_exhaustive]
pub struct Sequence {
    /// Which of them it is: 0 for the first.
    pub index: u32,
    /// How many codes hold the content: 2 to 16.
    pub total: u32,
    /// The parity of the whole content (its bytes XORed, 0 to 255), the
    /// same in each of its codes: codes of another content have another,
    /// mostly.
    pub parity: u32,
}

impl Sequence {
    /// The place `index` (0 for the first) among `total` codes of content
    /// whose parity is `parity`.
    pub fn new(index: u32, total: u32, parity: u32) -> Self {
        Self {
            index,
            total,
            parity,
        }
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
    matrix: Option<MatrixReader>,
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
            let points = points_of(&result, window);
            codes.extend(detected(&result, &points, window));
        }
        if let Some(reader) = &mut self.matrix {
            for _ in 0..MOST_MATRIX_CODES {
                let Some(result) = reader.read(pixels, window) else {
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
fn readers(options: &DecoderOptions) -> (Option<MultiUseMultiFormatReader>, Option<MatrixReader>) {
    let thorough = options.effort == Effort::Thorough;
    let (linear, matrix): (Vec<_>, Vec<_>) = options
        .formats
        .iter()
        .copied()
        .filter(|format| format.is_enabled())
        .partition(|format| format.is_linear());
    let linear = (!linear.is_empty()).then(|| {
        let mut reader = MultiUseMultiFormatReader::default();
        reader.set_hints(&hints(&linear, thorough));
        reader
    });
    (linear, MatrixReader::new(&matrix, hints(&matrix, thorough)))
}

/// The hints of a reader of `formats`.
fn hints(formats: &[BarcodeFormat], thorough: bool) -> DecodeHints {
    DecodeHints {
        PossibleFormats: Some(
            formats
                .iter()
                .map(|format| format.to_rxing())
                .collect::<HashSet<_>>(),
        ),
        TryHarder: Some(thorough),
        AlsoInverted: Some(thorough),
        // Code 128's reader then tells each FNC1 after the first, which
        // ends a GS1 field of varying length, as a GS character, rather
        // than leaving it out (the fields would run together). Only it
        // reads this hint.
        AssumeGs1: Some(true),
        ..DecodeHints::default()
    }
}

/// `pixels`, a window's copy, as rxing reads them.
fn bitmap(pixels: &[u8], window: Window) -> BinaryBitmap<HybridBinarizer<Luma8Source<'_>>> {
    let source = Luma8Source::new_with_slice(pixels, window.width, window.height)
        .expect("the window's pixels are width × height bytes");
    BinaryBitmap::new(HybridBinarizer::new(source))
}

/// The code `reader` reads in `pixels`; `None` when there is none it can
/// read.
fn read(
    reader: &mut MultiUseMultiFormatReader,
    pixels: &[u8],
    window: Window,
) -> Option<RXingResult> {
    // An error is a code not found, or one found that does not read: either
    // way none here.
    reader.decode_with_state(&mut bitmap(pixels, window)).ok()
}

/// The readers of the 2D formats asked for, each tried in turn: QR codes,
/// Data Matrix, Aztec, PDF417. rxing's `MultiUseMultiFormatReader` tries
/// them too, but after its QR reader ported from zxing-cpp it tries its
/// older one, which gives a code's codewords where the first gives the
/// bytes it holds, and costs most frames, which hold no code, a second
/// QR read (ADR 0014).
struct MatrixReader {
    hints: DecodeHints,
    /// rxing's QR reader ported from zxing-cpp.
    #[cfg(feature = "qr")]
    qr: Option<rxing::qrcode::cpp_port::QrReader>,
    #[cfg(feature = "2d")]
    data_matrix: Option<rxing::datamatrix::DataMatrixReader>,
    #[cfg(feature = "2d")]
    aztec: Option<rxing::aztec::AztecReader>,
    #[cfg(feature = "2d")]
    pdf417: Option<rxing::pdf417::PDF417Reader>,
}

impl MatrixReader {
    /// The readers of `formats`, all 2D and enabled, with `hints`; `None`
    /// for none.
    fn new(formats: &[BarcodeFormat], hints: DecodeHints) -> Option<Self> {
        if formats.is_empty() {
            return None;
        }
        Some(Self {
            hints,
            #[cfg(feature = "qr")]
            qr: asked(formats, BarcodeFormat::QrCode),
            #[cfg(feature = "2d")]
            data_matrix: asked(formats, BarcodeFormat::DataMatrix),
            #[cfg(feature = "2d")]
            aztec: asked(formats, BarcodeFormat::Aztec),
            #[cfg(feature = "2d")]
            pdf417: asked(formats, BarcodeFormat::Pdf417),
        })
    }

    /// The code read in `pixels`, a window's copy; light on dark too when
    /// the hints say so, as `MultiUseMultiFormatReader` reads.
    fn read(&mut self, pixels: &[u8], window: Window) -> Option<RXingResult> {
        let mut bitmap = bitmap(pixels, window);
        if let Some(found) = self.read_formats(&mut bitmap) {
            return Some(found);
        }
        if self.hints.AlsoInverted != Some(true) {
            return None;
        }
        bitmap.invert();
        self.read_formats(&mut bitmap)
    }

    /// The code the first reader to read one reads in `bitmap`.
    fn read_formats<B: Binarizer>(&mut self, bitmap: &mut BinaryBitmap<B>) -> Option<RXingResult> {
        let hints = &self.hints;
        // An error is a code not found, or one found that does not read:
        // either way none here.
        #[cfg(feature = "qr")]
        if let Some(reader) = &mut self.qr
            && let Ok(result) = reader.decode_with_hints(bitmap, hints)
        {
            return Some(result);
        }
        #[cfg(feature = "2d")]
        {
            if let Some(reader) = &mut self.data_matrix
                && let Ok(result) = reader.decode_with_hints(bitmap, hints)
            {
                return Some(result);
            }
            if let Some(reader) = &mut self.aztec
                && let Ok(result) = reader.decode_with_hints(bitmap, hints)
            {
                return Some(result);
            }
            if let Some(reader) = &mut self.pdf417
                && let Ok(result) = reader.decode_with_hints(bitmap, hints)
            {
                return Some(result);
            }
        }
        // Without a 2D format built in, there is no reader to try.
        #[cfg(not(any(feature = "qr", feature = "2d")))]
        let _ = (bitmap, hints);
        None
    }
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

/// A reader of `format` when `formats` has it.
#[cfg(any(feature = "qr", feature = "2d"))]
fn asked<T: Default>(formats: &[BarcodeFormat], format: BarcodeFormat) -> Option<T> {
    formats.contains(&format).then(T::default)
}

/// What rxing read in `window`, found at `points` of its pixels, placed in
/// the whole upright image; `None` for a format this crate does not offer.
fn detected(result: &RXingResult, points: &[Point], window: Window) -> Option<DetectedBarcode> {
    let format = BarcodeFormat::from_rxing(result.getBarcodeFormat())?;
    let metadata = result.getRXingResultMetadata();
    let symbology = match metadata.get(&RXingResultMetadataType::SYMBOLOGY_IDENTIFIER) {
        Some(RXingResultMetadataValue::SymbologyIdentifier(id)) => id.as_str(),
        _ => "",
    };
    let text = result.getText();
    // With `AssumeGs1`, Code 128's reader starts a GS1-128 code's text with
    // its symbology identifier, as Java's ZXing does.
    let text = match symbology {
        GS1_128 => text.strip_prefix(GS1_128).unwrap_or(text),
        _ => text,
    };
    // rxing's QR reader ported from zxing-cpp gives the bytes a code holds
    // as its raw bytes; the other readers give their codewords there, or
    // nothing.
    let bytes = match format {
        BarcodeFormat::QrCode => result.getRawBytes().to_vec(),
        _ => text_bytes(text, declares_eci(symbology)),
    };
    let points: Vec<Point> = points
        .iter()
        .map(|point| window.to_image(point.x, point.y))
        .collect();
    Some(DetectedBarcode {
        raw_value: text.to_owned(),
        bytes,
        format,
        gs1: is_gs1(symbology),
        sequence: sequence(result),
        bounding_box: Rect::around(&points),
        points,
    })
}

/// The symbology identifier (ISO/IEC 15424) of a GS1-128 code.
const GS1_128: &str = "]C1";

/// Whether a code of symbology identifier `id` holds GS1 data: GS1-128,
/// a QR code or a Data Matrix with FNC1 first (with an ECI or without).
fn is_gs1(id: &str) -> bool {
    matches!(id, GS1_128 | "]Q3" | "]Q4" | "]d2" | "]d5")
}

/// Whether a code of symbology identifier `id` declares its character set
/// (an ECI). rxing tells it of QR codes and Data Matrix only: its Aztec
/// and PDF417 identifiers say none whatever the code declares.
fn declares_eci(id: &str) -> bool {
    matches!(id, "]Q2" | "]Q4" | "]Q6" | "]d4" | "]d5" | "]d6")
}

/// The bytes a code of `text` holds, as rxing reads its bytes into text:
/// without an ECI each byte a character (ISO-8859-1), so a text of only
/// such characters is one byte each; else its UTF-8, exact where the
/// code's character set is UTF-8.
fn text_bytes(text: &str, eci: bool) -> Vec<u8> {
    if !eci
        && let Some(bytes) = text
            .chars()
            .map(|c| u8::try_from(u32::from(c)).ok())
            .collect()
    {
        return bytes;
    }
    text.as_bytes().to_vec()
}

/// The place of the code `result` read among the codes of one content
/// (Structured Append), which rxing tells of QR codes: their number, the
/// code's index in the high nibble and their total less one in the low
/// one, and the content's parity.
fn sequence(result: &RXingResult) -> Option<Sequence> {
    let metadata = result.getRXingResultMetadata();
    let Some(RXingResultMetadataValue::StructuredAppendSequence(number)) =
        metadata.get(&RXingResultMetadataType::STRUCTURED_APPEND_SEQUENCE)
    else {
        return None;
    };
    let Some(RXingResultMetadataValue::StructuredAppendParity(parity)) =
        metadata.get(&RXingResultMetadataType::STRUCTURED_APPEND_PARITY)
    else {
        return None;
    };
    let (number, parity) = (u8::try_from(*number).ok()?, u8::try_from(*parity).ok()?);
    let parity = u32::from(parity);
    let (index, total) = (u32::from(number >> 4), u32::from(number & 0xf) + 1);
    (index < total).then(|| Sequence::new(index, total, parity))
}
