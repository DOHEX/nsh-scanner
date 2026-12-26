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
    /// Interpret Code 39 as Full ASCII. Off by default, so `+A` stays
    /// literal. When on, `+A` reads as `a` and invalid pairs reject the code.
    pub code39_extended: bool,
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
            code39_extended: false,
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

    /// These options with Full ASCII interpretation of Code 39 enabled or disabled.
    pub fn with_code39_extended(mut self, enabled: bool) -> Self {
        self.code39_extended = enabled;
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

pub(crate) fn distinct_codes(mut codes: Vec<DetectedBarcode>) -> Vec<DetectedBarcode> {
    if codes.len() > 1 {
        let mut seen = HashSet::new();
        codes.retain(|code| seen.insert(code.key()));
    }
    codes
}

impl DetectedBarcode {
    pub(crate) fn key(&self) -> (BarcodeFormat, Vec<u8>) {
        (self.format, self.bytes.clone())
    }

    pub(crate) fn placed(mut self, place: impl Fn(Point) -> Point) -> Self {
        for point in &mut self.points {
            *point = place(*point);
        }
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

const MOST_MATRIX_CODES: usize = 4;

enum LinearRead {
    FirstLine,
    Confirm,
}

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
/// # assert_eq!(codes_in(photo.as_ref()).unwrap().len(), usize::from(cfg!(feature = "qr")));
/// ```
pub struct Decoder {
    linear: Option<MultiUseMultiFormatReader>,
    matrix: Option<MatrixReader>,
    options: DecoderOptions,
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
        let codes = self.try_window(&mut pixels, window, LinearRead::FirstLine);
        self.pixels = pixels;
        codes
    }

    pub(crate) fn decode_frame(
        &mut self,
        pixels: &mut [u8],
        window: Window,
    ) -> Vec<DetectedBarcode> {
        let linear = match self.options.effort {
            Effort::Fast => LinearRead::FirstLine,
            Effort::Thorough => LinearRead::Confirm,
        };
        self.try_window(pixels, window, linear)
            .unwrap_or_else(|error| {
                log::error!("nsh-scanner: {error}; the decoder starts over");
                Vec::new()
            })
    }

    fn try_window(
        &mut self,
        pixels: &mut [u8],
        window: Window,
        linear: LinearRead,
    ) -> Result<Vec<DetectedBarcode>, DecodeError> {
        panic::catch_unwind(AssertUnwindSafe(|| {
            self.read_window(pixels, window, linear)
        }))
        .map_err(|_| {
            (self.linear, self.matrix) = readers(&self.options);
            DecodeError::ReaderPanicked
        })
    }

    fn read_window(
        &mut self,
        pixels: &mut [u8],
        window: Window,
        linear: LinearRead,
    ) -> Vec<DetectedBarcode> {
        let mut codes = Vec::new();
        if let Some(reader) = &mut self.linear {
            codes.extend(linear.read(reader, pixels, window, &self.options));
        }
        if let Some(reader) = &mut self.matrix {
            for _ in 0..MOST_MATRIX_CODES {
                let Some(result) = reader.read(pixels, window) else {
                    break;
                };
                let points = points_of(&result, window);
                codes.extend(detected(&result, &points, window, &self.options));
                if !blank(pixels, window, &points) {
                    break;
                }
            }
        }
        codes
    }
}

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
        AssumeGs1: Some(true),
        ..DecodeHints::default()
    }
}

fn bitmap(pixels: &[u8], window: Window) -> BinaryBitmap<HybridBinarizer<Luma8Source<'_>>> {
    let source = Luma8Source::new_with_slice(pixels, window.width, window.height)
        .expect("the window's pixels are width × height bytes");
    BinaryBitmap::new(HybridBinarizer::new(source))
}

impl LinearRead {
    fn read(
        self,
        reader: &mut MultiUseMultiFormatReader,
        pixels: &[u8],
        window: Window,
        options: &DecoderOptions,
    ) -> Option<DetectedBarcode> {
        let mut read = |pixels: &[u8]| {
            let result = reader.decode_with_state(&mut bitmap(pixels, window)).ok()?;
            let points = points_of(&result, window);
            Some((detected(&result, &points, window, options)?, points))
        };
        let (first, points) = read(pixels)?;
        if matches!(self, Self::FirstLine) {
            return Some(first);
        }
        let mut remaining = pixels.to_vec();
        blank_line(&mut remaining, window, &points)?;
        let (second, points) = read(&remaining)?;
        let same =
            |a: &DetectedBarcode, b: &DetectedBarcode| a.format == b.format && a.bytes == b.bytes;
        if same(&first, &second) {
            return Some(first);
        }
        blank_line(&mut remaining, window, &points)?;
        let (third, _) = read(&remaining)?;
        [first, second].into_iter().find(|code| same(code, &third))
    }
}

fn blank_line(pixels: &mut [u8], window: Window, points: &[Point]) -> Option<()> {
    let [a, b, ..] = points else { return None };
    let width = window.width as usize;
    if a.y == b.y {
        pixels.chunks_exact_mut(width).nth(a.y as usize)?.fill(255);
    } else if a.x == b.x {
        for row in pixels.chunks_exact_mut(width) {
            *row.get_mut(a.x as usize)? = 255;
        }
    } else {
        return None;
    }
    Some(())
}

struct MatrixReader {
    hints: DecodeHints,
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

    fn read_formats<B: Binarizer>(&mut self, bitmap: &mut BinaryBitmap<B>) -> Option<RXingResult> {
        let hints = &self.hints;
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
        #[cfg(not(any(feature = "qr", feature = "2d")))]
        let _ = (bitmap, hints);
        None
    }
}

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

fn points_of(result: &RXingResult, window: Window) -> Vec<Point> {
    let format = result.getBarcodeFormat();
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

fn clockwise(corners: &mut [Point]) {
    let n = corners.len() as f32;
    let (x, y) = corners
        .iter()
        .fold((0.0, 0.0), |(x, y), p| (x + p.x / n, y + p.y / n));
    let angle = |p: &Point| (p.y - y).atan2(p.x - x);
    corners.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
    let first = corners
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (a.x + a.y).total_cmp(&(b.x + b.y)))
        .map_or(0, |(i, _)| i);
    corners.rotate_left(first);
}

#[cfg(any(feature = "qr", feature = "2d"))]
fn asked<T: Default>(formats: &[BarcodeFormat], format: BarcodeFormat) -> Option<T> {
    formats.contains(&format).then(T::default)
}

fn detected(
    result: &RXingResult,
    points: &[Point],
    window: Window,
    options: &DecoderOptions,
) -> Option<DetectedBarcode> {
    let format = BarcodeFormat::from_rxing(result.getBarcodeFormat())?;
    let metadata = result.getRXingResultMetadata();
    let symbology = match metadata.get(&RXingResultMetadataType::SYMBOLOGY_IDENTIFIER) {
        Some(RXingResultMetadataValue::SymbologyIdentifier(id)) => id.as_str(),
        _ => "",
    };
    let text = result.getText();
    let raw_value = match format {
        BarcodeFormat::Code39 if options.code39_extended => code39_full_ascii(text)?,
        _ if symbology == GS1_128 => text.strip_prefix(GS1_128).unwrap_or(text).to_owned(),
        _ => text.to_owned(),
    };
    let bytes = match format {
        BarcodeFormat::QrCode => result.getRawBytes().to_vec(),
        _ => text_bytes(&raw_value, declares_eci(symbology)),
    };
    let points: Vec<Point> = points
        .iter()
        .map(|point| window.to_image(point.x, point.y))
        .collect();
    Some(DetectedBarcode {
        raw_value,
        bytes,
        format,
        gs1: is_gs1(symbology),
        sequence: sequence(result),
        bounding_box: Rect::around(&points),
        points,
    })
}

fn code39_full_ascii(text: &str) -> Option<String> {
    let mut decoded = String::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        let value = match byte {
            b'+' | b'$' | b'%' | b'/' => match (byte, bytes.next()?) {
                (b'+', c @ b'A'..=b'Z') => c.to_ascii_lowercase(),
                (b'$', c @ b'A'..=b'Z') => c - b'A' + 1,
                (b'%', c @ b'A'..=b'E') => c - b'A' + 27,
                (b'%', c @ b'F'..=b'J') => c - b'F' + b';',
                (b'%', c @ b'K'..=b'O') => c - b'K' + b'[',
                (b'%', c @ b'P'..=b'T') => c - b'P' + b'{',
                (b'%', b'U') => 0,
                (b'%', b'V') => b'@',
                (b'%', b'W') => b'`',
                (b'%', b'X'..=b'Z') => 127,
                (b'/', c @ b'A'..=b'O') => c - b'A' + b'!',
                (b'/', b'Z') => b':',
                _ => return None,
            },
            _ => byte,
        };
        decoded.push(char::from(value));
    }
    Some(decoded)
}

const GS1_128: &str = "]C1";

fn is_gs1(id: &str) -> bool {
    matches!(id, GS1_128 | "]Q3" | "]Q4" | "]d2" | "]d5")
}

fn declares_eci(id: &str) -> bool {
    matches!(id, "]Q2" | "]Q4" | "]Q6" | "]d4" | "]d5" | "]d6")
}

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
