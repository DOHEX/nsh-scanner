//! How many codes nsh-scanner's decoder (rxing) reads in sets of photos,
//! format by format, and in how long; beside zxing-cpp's, with the
//! `zxing-cpp` feature (ADR 0015).
//!
//! Each argument is a directory of sets, a directory per set named for its
//! format (`qrcode-2`, `ean13-1`), as zxing-cpp's `test/samples` and
//! ZXing's `core/src/test/resources/blackbox` lay them out:
//!
//! ```sh
//! cd bench
//! cargo run --release -- <zxing-cpp>/test/samples <zxing>/core/src/test/resources/blackbox
//! cargo run --release --features zxing-cpp -- <dirs>   # needs CMake and a C++ compiler
//! ```
//!
//! An image's codes are in a file beside it, as zxing-cpp's test runner
//! reads them: `name.toml` (`Format`, and `TextPlain`, `TextEscaped` or
//! `TextHex` for each `[[symbol]]`), else `name.txt` (the text), else
//! `name.bin` (ZXing's: the text, a character for each byte), each looked
//! for after cutting the name at its last `-`, `_` or `!` too. Sets named
//! `none-*` or `falsepositives-*` hold no code: what is read there is
//! read wrongly. `multi-*` sets are read for every format.
//!
//! The images are read upright, as a camera's frames are: `Fast` as
//! nsh-scanner reads live frames (zxing-cpp without trying harder,
//! rotated or inverted), `Thorough` as it reads a held frame (zxing-cpp
//! with all three).
//!
//! `SHOW=<format>` (or `none`, for the sets without a code) prints to
//! stderr each image of that format where a reader missed a code or read
//! one it does not hold. `README.md` has the results and what they mean.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use image::GrayImage;
use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, Effort, LumaImage};

/// Every format nsh-scanner reads.
const ALL: [BarcodeFormat; 13] = [
    BarcodeFormat::QrCode,
    BarcodeFormat::DataMatrix,
    BarcodeFormat::Aztec,
    BarcodeFormat::Pdf417,
    BarcodeFormat::Ean13,
    BarcodeFormat::Ean8,
    BarcodeFormat::UpcA,
    BarcodeFormat::UpcE,
    BarcodeFormat::Code128,
    BarcodeFormat::Code39,
    BarcodeFormat::Code93,
    BarcodeFormat::Codabar,
    BarcodeFormat::Itf,
];

const EFFORTS: [Effort; 2] = [Effort::Fast, Effort::Thorough];

/// A code a decoder read.
struct Read {
    format: BarcodeFormat,
    text: String,
    bytes: Vec<u8>,
}

/// A code an image holds: its format, and what it holds where the image's
/// file tells it.
#[derive(Clone, Debug)]
struct Expected {
    format: BarcodeFormat,
    plain: Option<String>,
    escaped: Option<String>,
    hex: Option<String>,
}

impl Expected {
    fn of(format: BarcodeFormat) -> Self {
        Self {
            format,
            plain: None,
            escaped: None,
            hex: None,
        }
    }

    fn matches(&self, read: &Read) -> bool {
        let same = |a: &str, b: &str| same_text(self.format, a, b);
        read.format == self.format
            && self
                .plain
                .as_ref()
                .is_none_or(|text| same(text, &read.text))
            && self
                .escaped
                .as_ref()
                .is_none_or(|text| same(text, &escaped(&read.text)))
            && self
                .hex
                .as_ref()
                .is_none_or(|text| text.eq_ignore_ascii_case(&hex(&read.bytes)))
    }
}

/// What a set holds.
#[derive(Clone, Copy)]
enum Kind {
    /// Codes of one format, read for it alone.
    Codes(BarcodeFormat),
    /// Codes of several formats, read for every format.
    Multi,
    /// No code, read for every format.
    Nothing,
}

impl Kind {
    fn formats(self) -> Vec<BarcodeFormat> {
        match self {
            Self::Codes(format) => vec![format],
            Self::Multi | Self::Nothing => ALL.to_vec(),
        }
    }
}

struct Set {
    name: String,
    kind: Kind,
    images: Vec<(PathBuf, Vec<Expected>)>,
}

/// A decoder under test.
trait Reader {
    fn name(&self) -> &'static str;
    /// Reads `formats` as hard as `effort` says from now on.
    fn configure(&mut self, formats: &[BarcodeFormat], effort: Effort);
    fn read(&mut self, image: &GrayImage) -> Vec<Read>;
}

/// nsh-scanner's `Decoder`.
#[derive(Default)]
struct Rxing(Option<Decoder>);

impl Reader for Rxing {
    fn name(&self) -> &'static str {
        "rxing"
    }

    fn configure(&mut self, formats: &[BarcodeFormat], effort: Effort) {
        let options = DecoderOptions::default()
            .with_formats(formats.iter().copied())
            .with_effort(effort);
        self.0 = Some(Decoder::new(options));
    }

    fn read(&mut self, image: &GrayImage) -> Vec<Read> {
        let image = LumaImage::new(image.as_raw(), image.width(), image.height()).unwrap();
        let decoder = self.0.as_mut().expect("configured");
        decoder
            .decode(&image)
            .into_iter()
            .map(|code| Read {
                format: code.format,
                text: code.raw_value,
                bytes: code.bytes,
            })
            .collect()
    }
}

#[cfg(feature = "zxing-cpp")]
mod zxing {
    use image::GrayImage;
    use nsh_scanner::{BarcodeFormat, Effort};
    use zxingcpp::{BarcodeFormat as Z, BarcodeReader, ImageFormat, ImageView, TextMode};

    use super::{Read, Reader};

    #[derive(Default)]
    pub struct ZxingCpp(Option<BarcodeReader>);

    fn to_z(format: BarcodeFormat) -> Z {
        match format {
            BarcodeFormat::QrCode => Z::QRCode,
            BarcodeFormat::DataMatrix => Z::DataMatrix,
            BarcodeFormat::Aztec => Z::Aztec,
            BarcodeFormat::Pdf417 => Z::PDF417,
            BarcodeFormat::Ean13 => Z::EAN13,
            BarcodeFormat::Ean8 => Z::EAN8,
            BarcodeFormat::UpcA => Z::UPCA,
            BarcodeFormat::UpcE => Z::UPCE,
            BarcodeFormat::Code128 => Z::Code128,
            BarcodeFormat::Code39 => Z::Code39,
            BarcodeFormat::Code93 => Z::Code93,
            BarcodeFormat::Codabar => Z::Codabar,
            BarcodeFormat::Itf => Z::ITF,
            _ => Z::None,
        }
    }

    /// The format of a code zxing-cpp read; `None` for one nsh-scanner
    /// does not offer (Micro QR, rMQR, MicroPDF417).
    fn from_z(format: Z) -> Option<BarcodeFormat> {
        Some(match format {
            Z::QRCode | Z::QRCodeModel1 | Z::QRCodeModel2 => BarcodeFormat::QrCode,
            Z::DataMatrix => BarcodeFormat::DataMatrix,
            Z::Aztec | Z::AztecCode => BarcodeFormat::Aztec,
            Z::PDF417 | Z::CompactPDF417 => BarcodeFormat::Pdf417,
            Z::EAN13 | Z::ISBN => BarcodeFormat::Ean13,
            Z::EAN8 => BarcodeFormat::Ean8,
            Z::UPCA => BarcodeFormat::UpcA,
            Z::UPCE => BarcodeFormat::UpcE,
            Z::Code128 => BarcodeFormat::Code128,
            Z::Code39 => BarcodeFormat::Code39,
            Z::Code93 => BarcodeFormat::Code93,
            Z::Codabar => BarcodeFormat::Codabar,
            Z::ITF => BarcodeFormat::Itf,
            _ => return None,
        })
    }

    impl Reader for ZxingCpp {
        fn name(&self) -> &'static str {
            "zxing-cpp"
        }

        fn configure(&mut self, formats: &[BarcodeFormat], effort: Effort) {
            let formats: Vec<Z> = formats.iter().map(|&f| to_z(f)).collect();
            let thorough = effort == Effort::Thorough;
            self.0 = Some(
                zxingcpp::read()
                    .formats(formats)
                    .try_harder(thorough)
                    .try_rotate(thorough)
                    .try_invert(thorough)
                    .text_mode(TextMode::Plain),
            );
        }

        fn read(&mut self, image: &GrayImage) -> Vec<Read> {
            let view = ImageView::from_slice(
                image.as_raw(),
                image.width(),
                image.height(),
                ImageFormat::Lum,
            )
            .unwrap();
            let reader = self.0.as_ref().expect("configured");
            reader
                .from(view)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|code| {
                    Some(Read {
                        format: from_z(code.format())?,
                        text: code.text(),
                        bytes: code.bytes(),
                    })
                })
                .collect()
        }
    }
}

/// What a reader did with a set, read as hard as an effort says.
#[derive(Default, Clone, Copy)]
struct Tally {
    images: usize,
    codes: usize,
    read: usize,
    /// Codes read that the images do not hold: misread, or not there.
    wrong: usize,
    time: Duration,
}

impl std::ops::AddAssign for Tally {
    fn add_assign(&mut self, other: Self) {
        self.images += other.images;
        self.codes += other.codes;
        self.read += other.read;
        self.wrong += other.wrong;
        self.time += other.time;
    }
}

fn main() {
    let mut per_set = false;
    let mut roots = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--sets" => per_set = true,
            _ => roots.push(PathBuf::from(arg)),
        }
    }
    if roots.is_empty() {
        eprintln!("usage: nsh-scanner-bench [--sets] <directory of sets>...");
        std::process::exit(2);
    }
    let mut readers: Vec<Box<dyn Reader>> = vec![Box::new(Rxing::default())];
    #[cfg(feature = "zxing-cpp")]
    readers.push(Box::new(zxing::ZxingCpp::default()));

    // (set label, kind) -> reader -> effort -> tally
    let mut tallies: Vec<(String, Kind, Vec<[Tally; 2]>)> = Vec::new();
    for root in &roots {
        for set in sets(root) {
            let images: Vec<(&Path, GrayImage, &[Expected])> = set
                .images
                .iter()
                .filter_map(|(path, expected)| match image::open(path) {
                    Ok(image) => Some((path.as_path(), image.to_luma8(), expected.as_slice())),
                    Err(error) => {
                        eprintln!("skipped {}: {error}", path.display());
                        None
                    }
                })
                .collect();
            let mut by_reader = Vec::new();
            for reader in &mut readers {
                let mut by_effort = [Tally::default(); 2];
                for (n, effort) in EFFORTS.into_iter().enumerate() {
                    reader.configure(&set.kind.formats(), effort);
                    by_effort[n] = run(reader.as_mut(), &images);
                }
                by_reader.push(by_effort);
            }
            let label = format!(
                "{}/{}",
                root.file_name().unwrap_or_default().to_string_lossy(),
                set.name
            );
            eprintln!("read {label}");
            tallies.push((label, set.kind, by_reader));
        }
    }

    let names: Vec<&str> = readers.iter().map(|r| r.name()).collect();
    for (n, effort) in EFFORTS.into_iter().enumerate() {
        println!("\n### {effort:?}\n");
        print_header("format", &names);
        // By format, then the sets without a code.
        let mut by_format: BTreeMap<&str, Vec<Tally>> = BTreeMap::new();
        for (_, kind, by_reader) in &tallies {
            let key = match kind {
                Kind::Codes(format) => format.name(),
                Kind::Multi => "(several in one image)",
                Kind::Nothing => "(no code)",
            };
            let entry = by_format
                .entry(key)
                .or_insert_with(|| vec![Tally::default(); names.len()]);
            for (sum, efforts) in entry.iter_mut().zip(by_reader) {
                *sum += efforts[n];
            }
        }
        let mut totals = vec![Tally::default(); names.len()];
        for (format, sums) in &by_format {
            print_row(format, sums);
            if !format.starts_with('(') {
                for (total, sum) in totals.iter_mut().zip(sums) {
                    *total += *sum;
                }
            }
        }
        print_row("**all formats**", &totals);
        if per_set {
            println!();
            print_header("set", &names);
            for (label, _, by_reader) in &tallies {
                let sums: Vec<Tally> = by_reader.iter().map(|efforts| efforts[n]).collect();
                print_row(label, &sums);
            }
        }
    }
}

fn print_header(first: &str, names: &[&str]) {
    let mut line = format!("| {first} | images | codes |");
    let mut rule = String::from("|---|---:|---:|");
    for name in names {
        let _ = write!(line, " {name} read | {name} wrong | {name} ms/image |");
        rule.push_str("---:|---:|---:|");
    }
    println!("{line}\n{rule}");
}

fn print_row(label: &str, sums: &[Tally]) {
    let first = sums[0];
    let mut line = format!("| {label} | {} | {} |", first.images, first.codes);
    for sum in sums {
        let ms = if sum.images == 0 {
            0.0
        } else {
            sum.time.as_secs_f64() * 1000.0 / sum.images as f64
        };
        let read = if sum.codes == 0 {
            "-".to_owned()
        } else {
            format!(
                "{} ({:.0}%)",
                sum.read,
                100.0 * sum.read as f64 / sum.codes as f64
            )
        };
        let _ = write!(line, " {read} | {} | {ms:.1} |", sum.wrong);
    }
    println!("{line}");
}

/// What `reader` reads in `images`: each code an image holds is read when a
/// code read matches it; a code read that matches none is wrong.
fn run(reader: &mut dyn Reader, images: &[(&Path, GrayImage, &[Expected])]) -> Tally {
    let show = std::env::var("SHOW").ok();
    let mut tally = Tally::default();
    for (path, image, expected) in images {
        let start = Instant::now();
        let mut codes = reader.read(image);
        tally.time += start.elapsed();
        tally.images += 1;
        tally.codes += expected.len();
        let before = tally.read;
        for wanted in *expected {
            if let Some(at) = codes.iter().position(|code| wanted.matches(code)) {
                codes.remove(at);
                tally.read += 1;
            }
        }
        let nothing = expected.is_empty() && show.as_deref() == Some("none");
        if (nothing
            || show
                .as_deref()
                .is_some_and(|f| expected.iter().any(|e| e.format.name() == f)))
            && (!codes.is_empty() || tally.read - before < expected.len())
        {
            let short = |t: &str| t.chars().take(60).collect::<String>();
            let wanted: Vec<String> = expected
                .iter()
                .map(|e| short(&format!("{:?}{:?}{:?}", e.plain, e.escaped, e.hex)))
                .collect();
            eprintln!("{} {}: wanted {wanted:?}", reader.name(), path.display());
            for code in &codes {
                eprintln!("    read {} {:?}", code.format.name(), short(&code.text));
            }
        }
        tally.wrong += codes.len();
    }
    tally
}

/// The sets in `root` nsh-scanner has formats for, by name.
fn sets(root: &Path) -> Vec<Set> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()))
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .filter_map(|dir| {
            let name = dir.file_name()?.to_string_lossy().into_owned();
            // Codes with EAN add-ons, extended Code 39: nsh-scanner reads
            // neither.
            if name.contains("ext") {
                return None;
            }
            // ZXing's Macro PDF417 set: one content in several images,
            // its text told whole for each.
            if name == "pdf417-4" && !dir.join("!defaults.toml").exists() {
                return None;
            }
            let kind = match name.split('-').next()? {
                "none" | "falsepositives" => Kind::Nothing,
                "multi" => Kind::Multi,
                prefix => Kind::Codes(set_format(prefix)?),
            };
            let defaults = read_toml(&dir.join("!defaults.toml")).unwrap_or_default();
            let images = images(&dir)
                .into_iter()
                .map(|path| {
                    let expected = match kind {
                        Kind::Nothing => Vec::new(),
                        Kind::Codes(format) => expected(&path, Some(format), &defaults),
                        Kind::Multi => expected(&path, None, &defaults),
                    };
                    (path, expected)
                })
                .collect::<Vec<_>>();
            // ZXing's multi sets tell no codes per image.
            if matches!(kind, Kind::Multi) && images.iter().all(|(_, e)| e.is_empty()) {
                return None;
            }
            Some(Set { name, kind, images })
        })
        .collect()
}

fn images(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension().is_some_and(|ext| {
                matches!(
                    ext.to_string_lossy().to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp"
                )
            })
        })
        .collect();
    paths.sort();
    paths
}

/// The format of a set named `prefix-n`.
fn set_format(prefix: &str) -> Option<BarcodeFormat> {
    Some(match prefix {
        "qrcode" => BarcodeFormat::QrCode,
        "datamatrix" => BarcodeFormat::DataMatrix,
        "aztec" => BarcodeFormat::Aztec,
        "pdf417" => BarcodeFormat::Pdf417,
        "ean13" => BarcodeFormat::Ean13,
        "ean8" => BarcodeFormat::Ean8,
        "upca" => BarcodeFormat::UpcA,
        "upce" => BarcodeFormat::UpcE,
        "code128" => BarcodeFormat::Code128,
        "code39" => BarcodeFormat::Code39,
        "code93" => BarcodeFormat::Code93,
        "codabar" => BarcodeFormat::Codabar,
        "itf" => BarcodeFormat::Itf,
        _ => return None,
    })
}

/// A format as zxing-cpp's `.toml` files name it.
fn named_format(name: &str) -> Option<BarcodeFormat> {
    Some(match name {
        "QR Code" | "QRCode" => BarcodeFormat::QrCode,
        "Data Matrix" | "DataMatrix" => BarcodeFormat::DataMatrix,
        "Aztec" => BarcodeFormat::Aztec,
        "PDF417" => BarcodeFormat::Pdf417,
        "EAN-13" | "EAN13" => BarcodeFormat::Ean13,
        "EAN-8" | "EAN8" => BarcodeFormat::Ean8,
        "UPC-A" | "UPCA" => BarcodeFormat::UpcA,
        "UPC-E" | "UPCE" => BarcodeFormat::UpcE,
        "Code 128" | "Code128" => BarcodeFormat::Code128,
        "Code 39" | "Code39" => BarcodeFormat::Code39,
        "Code 93" | "Code93" => BarcodeFormat::Code93,
        "Codabar" => BarcodeFormat::Codabar,
        "ITF" => BarcodeFormat::Itf,
        _ => return None,
    })
}

/// A `.toml` file of zxing-cpp's, which its own reader reads more loosely
/// than TOML: control characters in strings (a GS1 code's GS) and keys
/// without a value.
fn read_toml(path: &Path) -> Option<toml::Table> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut strict = String::with_capacity(text.len());
    for line in text.lines() {
        if line
            .split_once('=')
            .is_some_and(|(_, value)| value.trim().is_empty())
        {
            continue;
        }
        for c in line.chars() {
            if c.is_control() && c != '\t' {
                let _ = write!(strict, "\\u{:04X}", u32::from(c));
            } else {
                strict.push(c);
            }
        }
        strict.push('\n');
    }
    match strict.parse::<toml::Table>() {
        Ok(table) => Some(table),
        Err(error) => {
            eprintln!("skipped {}: {error}", path.display());
            None
        }
    }
}

/// The codes the image at `path` holds, in `format` unless its file says.
fn expected(path: &Path, format: Option<BarcodeFormat>, defaults: &toml::Table) -> Vec<Expected> {
    let Some(data) = data_file(path) else {
        return Vec::new();
    };
    match data.extension().and_then(|e| e.to_str()) {
        Some("toml") => {
            let Some(file) = read_toml(&data) else {
                return Vec::new();
            };
            let mut top = defaults.clone();
            let mut symbols = Vec::new();
            for (key, value) in file {
                match (key.as_str(), value) {
                    ("symbol", toml::Value::Array(list)) => symbols = list,
                    (_, value) => {
                        top.insert(key, value);
                    }
                }
            }
            let records: Vec<toml::Table> = if symbols.is_empty() {
                vec![top]
            } else {
                symbols
                    .into_iter()
                    .filter_map(|symbol| {
                        let mut record = top.clone();
                        record.extend(symbol.as_table()?.clone());
                        Some(record)
                    })
                    .collect()
            };
            records
                .iter()
                .filter_map(|record| {
                    let text = |key: &str| record.get(key)?.as_str().map(str::to_owned);
                    let format = match text("Format") {
                        Some(name) => named_format(&name)?,
                        None => format?,
                    };
                    Some(Expected {
                        plain: text("TextPlain"),
                        escaped: text("TextEscaped"),
                        hex: text("TextHex"),
                        ..Expected::of(format)
                    })
                })
                .collect()
        }
        Some("txt") => {
            let (Some(format), Ok(text)) = (format, std::fs::read(&data)) else {
                return Vec::new();
            };
            vec![Expected {
                escaped: Some(escaped(&String::from_utf8_lossy(&text))),
                ..Expected::of(format)
            }]
        }
        Some("bin") => {
            let (Some(format), Ok(bytes)) = (format, std::fs::read(&data)) else {
                return Vec::new();
            };
            let text: String = bytes.iter().map(|&b| char::from(b)).collect();
            vec![Expected {
                escaped: Some(escaped(&text)),
                ..Expected::of(format)
            }]
        }
        _ => Vec::new(),
    }
}

/// The file telling what the image at `path` holds: `name.toml`,
/// `name.txt` or `name.bin`, for its name and for its name cut at its last
/// `-`, `_` or `!`, as zxing-cpp's test runner looks for it.
fn data_file(path: &Path) -> Option<PathBuf> {
    let dir = path.parent()?;
    let mut stem = path.file_stem()?.to_string_lossy().into_owned();
    loop {
        for ext in ["toml", "txt", "bin"] {
            let candidate = dir.join(format!("{stem}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let cut = stem.rfind(['-', '_', '!'])?;
        stem.truncate(cut);
    }
}

/// `text` with its non-graphical characters named, as zxing-cpp's
/// `EscapeNonGraphical` names them (`<GS>`, `<U+A0>`).
fn escaped(text: &str) -> String {
    const ASCII: [&str; 32] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "HT", "LF", "VT", "FF", "CR",
        "SO", "SI", "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB",
        "ESC", "FS", "GS", "RS", "US",
    ];
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let n = u32::from(c);
        if n < 32 {
            let _ = write!(out, "<{}>", ASCII[n as usize]);
        } else if n == 127 {
            out.push_str("<DEL>");
        } else if n < 128 {
            out.push(c);
        } else if c.is_control()
            || c.is_whitespace()
            || matches!(c, '\u{a0}' | '\u{2000}' | '\u{2007}' | '\u{fffd}')
        {
            let width = if n < 256 { 2 } else { 4 };
            let _ = write!(out, "<U+{n:0width$X}>");
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether `a` and `b` are one text of a code of `format`, where the two
/// decoders and their sets write it apart: a UPC-A code's 12 digits or
/// their EAN-13 (a 0 first); a UPC-E code's 8 digits or the UPC-A, or
/// EAN-13, they stand for; a Codabar code with its start and stop
/// characters or without.
fn same_text(format: BarcodeFormat, a: &str, b: &str) -> bool {
    a == b || {
        let (a, b) = (canonical(format, a), canonical(format, b));
        a.is_some() && a == b
    }
}

fn canonical(format: BarcodeFormat, text: &str) -> Option<String> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    match format {
        BarcodeFormat::UpcA | BarcodeFormat::UpcE if digits => {
            let text = match text.len() {
                8 if format == BarcodeFormat::UpcE => upce_as_upca(text),
                13 => text.strip_prefix('0')?.to_owned(),
                _ => text.to_owned(),
            };
            (text.len() == 12).then_some(text)
        }
        BarcodeFormat::Codabar => {
            let ends = |c: char| "ABCDTNE*abcdtne".contains(c);
            let inner = text.strip_prefix(ends).and_then(|t| t.strip_suffix(ends));
            Some(inner.unwrap_or(text).to_owned())
        }
        _ => None,
    }
}

/// The UPC-A an 8-digit UPC-E code stands for.
fn upce_as_upca(e: &str) -> String {
    let d: Vec<char> = e.chars().collect();
    let (n, m, c) = (d[0], &d[1..7], d[7]);
    let body: String = match m[5] {
        '0' | '1' | '2' => [m[0], m[1], m[5], '0', '0', '0', '0', m[2], m[3], m[4]]
            .iter()
            .collect(),
        '3' => [m[0], m[1], m[2], '0', '0', '0', '0', '0', m[3], m[4]]
            .iter()
            .collect(),
        '4' => [m[0], m[1], m[2], m[3], '0', '0', '0', '0', '0', m[4]]
            .iter()
            .collect(),
        _ => [m[0], m[1], m[2], m[3], m[4], '0', '0', '0', '0', m[5]]
            .iter()
            .collect(),
    };
    format!("{n}{body}{c}")
}

/// `bytes` in hex, as zxing-cpp's `TextHex`: `"E1 A1"`.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for (i, byte) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let _ = write!(out, "{byte:02X}");
    }
    out
}
