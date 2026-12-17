//! The decoder on photos of real codes (ZXing's black-box images, taken
//! with phones): what it reads, in each rotation a camera stores frames
//! in, within a region, and from rows with padding.

use std::path::{Path, PathBuf};

use image::{GrayImage, imageops};
use nsh_scanner::{
    BarcodeFormat, Decoder, DecoderOptions, DetectedBarcode, Effort, ImageError, LumaImage, Point,
    Region, Rotation, Sequence,
};

/// A photo of a code and the text it holds.
struct Photo {
    name: String,
    pixels: GrayImage,
    text: String,
}

fn fixtures(set: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/zxing")
        .join(set)
}

/// Every photo of `set`, by name.
fn photos(set: &str) -> Vec<Photo> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(fixtures(set))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| Photo {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            pixels: image::open(&path).unwrap().to_luma8(),
            text: std::fs::read_to_string(path.with_extension("txt")).unwrap(),
        })
        .collect()
}

/// The photo `name` of `set`.
fn photo(set: &str, name: &str) -> Photo {
    photos(set).into_iter().find(|p| p.name == name).unwrap()
}

fn decoder(formats: &[BarcodeFormat], effort: Effort, region: Region) -> Decoder {
    let mut options = DecoderOptions::default();
    options.formats = formats.to_vec();
    options.effort = effort;
    options.region = region;
    Decoder::new(options)
}

/// What `decoder` reads in `pixels`, stored upright.
fn decode(decoder: &mut Decoder, pixels: &GrayImage) -> Vec<DetectedBarcode> {
    let image = LumaImage::new(pixels.as_raw(), pixels.width(), pixels.height()).unwrap();
    decoder.decode(&image)
}

/// How many photos of `set` read as their text; fails on any read as
/// another text or format.
fn reads(set: &str, format: BarcodeFormat, effort: Effort) -> usize {
    let mut decoder = decoder(&[format], effort, Region::WHOLE);
    let photos = photos(set);
    let mut read = 0;
    for photo in &photos {
        if let Some(code) = decode(&mut decoder, &photo.pixels).first() {
            assert_eq!(code.format, format, "{set}/{}", photo.name);
            assert_eq!(code.raw_value, photo.text, "{set}/{}", photo.name);
            read += 1;
        }
    }
    println!("{set} {effort:?}: {read} of {}", photos.len());
    read
}

/// Fails unless each set reads at least its count of photos.
fn read_at_least(sets: &[(&str, BarcodeFormat, Effort, usize)]) {
    let short: Vec<String> = sets
        .iter()
        .filter_map(|&(set, format, effort, least)| {
            let read = reads(set, format, effort);
            (read < least).then(|| format!("{set} {effort:?}: {read} < {least}"))
        })
        .collect();
    assert!(short.is_empty(), "{short:?}");
}

// The least each set reads: what the decoder reads today, so that a change
// reading fewer fails. ZXing's own decoder reads, upright and trying harder:
// qrcode-4 36 of 48, qrcode-5 19 of 19, ean13-3 55 of 55, code128-1 7 of 7.

#[test]
fn photos_of_qr_codes_read_as_their_text() {
    read_at_least(&[
        // 09.png reads with rxing's older QR reader only, which the decoder
        // does not use (ADR 0014).
        ("qrcode-4", BarcodeFormat::QrCode, Effort::Thorough, 36),
        ("qrcode-4", BarcodeFormat::QrCode, Effort::Fast, 36),
        ("qrcode-5", BarcodeFormat::QrCode, Effort::Thorough, 19),
        ("qrcode-5", BarcodeFormat::QrCode, Effort::Fast, 19),
    ]);
}

#[test]
#[cfg(feature = "linear")]
fn photos_of_linear_codes_read_as_their_text() {
    read_at_least(&[
        ("ean13-3", BarcodeFormat::Ean13, Effort::Thorough, 55),
        ("ean13-3", BarcodeFormat::Ean13, Effort::Fast, 54),
        ("code128-1", BarcodeFormat::Code128, Effort::Thorough, 7),
        ("code128-1", BarcodeFormat::Code128, Effort::Fast, 7),
    ]);
}

/// `upright` as a camera stores it when `rotation` stands it upright.
fn stored(upright: &GrayImage, rotation: Rotation) -> GrayImage {
    match rotation {
        Rotation::Upright => upright.clone(),
        // Turned a quarter counterclockwise: a quarter clockwise stands it.
        Rotation::Clockwise90 => imageops::rotate270(upright),
        Rotation::Clockwise180 => imageops::rotate180(upright),
        Rotation::Clockwise270 => imageops::rotate90(upright),
        _ => unreachable!(),
    }
}

/// What `decoder` reads in `upright` stored as `rotation` says.
fn decode_stored(
    decoder: &mut Decoder,
    upright: &GrayImage,
    rotation: Rotation,
) -> Vec<DetectedBarcode> {
    let pixels = stored(upright, rotation);
    let image = LumaImage::new(pixels.as_raw(), pixels.width(), pixels.height())
        .unwrap()
        .rotated(rotation);
    decoder.decode(&image)
}

const ROTATIONS: [Rotation; 4] = [
    Rotation::Upright,
    Rotation::Clockwise90,
    Rotation::Clockwise180,
    Rotation::Clockwise270,
];

#[test]
fn a_frame_stored_in_any_rotation_reads_as_the_upright_image() {
    let photo = photo("qrcode-5", "01.png");
    let mut decoder = decoder(&[BarcodeFormat::QrCode], Effort::Fast, Region::WHOLE);
    let upright = decode(&mut decoder, &photo.pixels);
    assert_eq!(upright.len(), 1);
    assert_eq!(upright[0].raw_value, photo.text);
    // The corners of the code, in the upright photo.
    assert_eq!(upright[0].points.len(), 4, "{:?}", upright[0].points);
    for rotation in ROTATIONS {
        assert_eq!(
            decode_stored(&mut decoder, &photo.pixels, rotation),
            upright,
            "{rotation:?}"
        );
    }
}

#[test]
#[cfg(feature = "linear")]
fn a_linear_code_reads_quickly_only_once_the_frame_is_upright() {
    let photo = photo("ean13-3", "01.png");
    let mut decoder = decoder(&[BarcodeFormat::Ean13], Effort::Fast, Region::WHOLE);
    let upright = decode(&mut decoder, &photo.pixels);
    assert_eq!(upright.len(), 1);
    assert_eq!(upright[0].raw_value, photo.text);
    // The ends of the line read across the bars.
    assert_eq!(upright[0].points.len(), 2, "{:?}", upright[0].points);
    // As the back camera stores it, the bars lie across the frame's rows.
    let sensor = stored(&photo.pixels, Rotation::Clockwise90);
    assert!(decode(&mut decoder, &sensor).is_empty());
    assert_eq!(
        decode_stored(&mut decoder, &photo.pixels, Rotation::Clockwise90),
        upright
    );
}

#[test]
fn a_region_reads_only_its_pixels_and_places_codes_in_the_whole_image() {
    let photo = photo("qrcode-5", "01.png");
    assert_eq!((photo.pixels.width(), photo.pixels.height()), (240, 240));
    let alone = decode(
        &mut decoder(&[BarcodeFormat::QrCode], Effort::Fast, Region::WHOLE),
        &photo.pixels,
    );
    assert_eq!(alone.len(), 1);
    // The photo at (480, 240) of a gray frame four times as wide and high.
    let mut frame = GrayImage::from_pixel(960, 960, image::Luma([128]));
    imageops::replace(&mut frame, &photo.pixels, 480, 240);

    let around = Region::new(0.5, 0.25, 0.25, 0.25);
    let found = decode(
        &mut decoder(&[BarcodeFormat::QrCode], Effort::Fast, around),
        &frame,
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].raw_value, photo.text);
    let moved: Vec<Point> = alone[0]
        .points
        .iter()
        .map(|p| Point::new(p.x + 480.0, p.y + 240.0))
        .collect();
    assert_eq!(found[0].points, moved);
    assert_eq!(found[0].bounding_box.x, alone[0].bounding_box.x + 480.0);
    assert_eq!(found[0].bounding_box.y, alone[0].bounding_box.y + 240.0);

    let beside = Region::new(0.0, 0.25, 0.5, 0.25);
    assert!(
        decode(
            &mut decoder(&[BarcodeFormat::QrCode], Effort::Fast, beside),
            &frame
        )
        .is_empty()
    );
}

#[test]
fn rows_with_padding_read_as_packed_rows() {
    let photo = photo("qrcode-5", "01.png");
    let mut decoder = decoder(&[BarcodeFormat::QrCode], Effort::Fast, Region::WHOLE);
    let (width, height) = (photo.pixels.width(), photo.pixels.height());
    let (w, h) = (width as usize, height as usize);
    let stride = w + 16;
    // Padding of white after each row; the last row ends at its last pixel.
    let mut padded = vec![255u8; stride * (h - 1) + w];
    for (y, row) in photo.pixels.as_raw().chunks(w).enumerate() {
        padded[y * stride..y * stride + w].copy_from_slice(row);
    }
    for rotation in ROTATIONS {
        let packed = LumaImage::new(photo.pixels.as_raw(), width, height)
            .unwrap()
            .rotated(rotation);
        let expected = decoder.decode(&packed);
        assert_eq!(expected.len(), 1, "{rotation:?}");
        let with_padding = LumaImage::with_row_stride(&padded, width, height, stride)
            .unwrap()
            .rotated(rotation);
        assert_eq!(decoder.decode(&with_padding), expected, "{rotation:?}");
    }
}

/// Photos `a` and `b` side by side on a gray frame.
fn side_by_side(a: &GrayImage, b: &GrayImage) -> GrayImage {
    let mut frame = GrayImage::from_pixel(
        a.width() + b.width() + 120,
        a.height().max(b.height()) + 80,
        image::Luma([128]),
    );
    imageops::replace(&mut frame, a, 40, 40);
    imageops::replace(&mut frame, b, i64::from(a.width()) + 80, 40);
    frame
}

/// The texts read, sorted.
fn texts(codes: &[DetectedBarcode]) -> Vec<&str> {
    let mut texts: Vec<&str> = codes.iter().map(|c| c.raw_value.as_str()).collect();
    texts.sort();
    texts
}

#[test]
#[cfg(feature = "linear")]
fn a_frame_with_a_2d_and_a_linear_code_reads_both() {
    let (qr, ean) = (photo("qrcode-5", "01.png"), photo("ean13-3", "01.png"));
    let frame = side_by_side(&qr.pixels, &ean.pixels);
    let mut wanted = vec![qr.text.as_str(), ean.text.as_str()];
    wanted.sort();
    for effort in [Effort::Fast, Effort::Thorough] {
        let mut decoder = decoder(
            &[BarcodeFormat::QrCode, BarcodeFormat::Ean13],
            effort,
            Region::WHOLE,
        );
        assert_eq!(texts(&decode(&mut decoder, &frame)), wanted, "{effort:?}");
    }
}

#[test]
fn a_frame_with_two_qr_codes_reads_both() {
    let (a, b) = (photo("qrcode-5", "01.png"), photo("qrcode-5", "16.png"));
    assert_ne!(a.text, b.text);
    let frame = side_by_side(&a.pixels, &b.pixels);
    let mut decoder = decoder(&[BarcodeFormat::QrCode], Effort::Fast, Region::WHOLE);
    let codes = decode(&mut decoder, &frame);
    let mut wanted = vec![a.text.as_str(), b.text.as_str()];
    wanted.sort();
    assert_eq!(texts(&codes), wanted);
    // Each in its own place: the second photo starts 320 pixels right.
    let lefts: Vec<f32> = codes.iter().map(|c| c.bounding_box.x).collect();
    assert!(
        lefts.iter().any(|&x| x < 280.0) && lefts.iter().any(|&x| x >= 320.0),
        "{lefts:?}"
    );
}

/// Codes made in `tests/fixtures/generated` by `qrencode -s 6 -m 4` and
/// `zint --scale=6` (`--scale=3` for PDF417), and their texts.
const GENERATED: [(BarcodeFormat, &str, &str); 4] = [
    (
        BarcodeFormat::QrCode,
        "qr_code",
        "https://github.com/DOHEX/nsh-scanner/blob/main/README.md#scannerview-points-order",
    ),
    (
        BarcodeFormat::DataMatrix,
        "data_matrix",
        "nsh-scanner data matrix",
    ),
    (BarcodeFormat::Aztec, "aztec", "nsh-scanner aztec"),
    (BarcodeFormat::Pdf417, "pdf417", "nsh-scanner pdf417"),
];

/// `code` on white, nearer the top-left than the bottom-right, so a point
/// turned the wrong way lands elsewhere.
fn off_center(code: &GrayImage) -> GrayImage {
    let mut image = GrayImage::from_pixel(code.width() + 160, code.height() + 88, [255].into());
    imageops::overlay(&mut image, code, 40, 16);
    image
}

/// The corners of the dark pixels of `image`, clockwise from the top-left.
fn dark_corners(image: &GrayImage) -> [Point; 4] {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel.0[0] < 128 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    let [left, top, right, bottom] = [left, top, right, bottom].map(|v| v as f32);
    [
        Point::new(left, top),
        Point::new(right, top),
        Point::new(right, bottom),
        Point::new(left, bottom),
    ]
}

/// A 2D code's points are its four corners, clockwise from the top-left,
/// whichever way it is turned or mirrored, quickly read or thoroughly; an
/// app joining them in order draws its outline.
#[test]
fn a_2d_codes_points_are_its_corners_clockwise_from_the_top_left() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated");
    for (format, name, text) in GENERATED {
        // Aztec, Data Matrix and PDF417 only with the `2d` feature.
        if !format.is_enabled() {
            continue;
        }
        let code = image::open(dir.join(format!("{name}.png")))
            .unwrap()
            .to_luma8();
        let plain = off_center(&code);
        let mirrored = imageops::flip_horizontal(&plain);
        // rxing reads no mirrored PDF417 code.
        let sides = if format == BarcodeFormat::Pdf417 {
            &[(&plain, "plain")][..]
        } else {
            &[(&plain, "plain"), (&mirrored, "mirrored")][..]
        };
        for &(side, side_name) in sides {
            for (turned, turn) in [
                (side.clone(), 0),
                (imageops::rotate90(side), 90),
                (imageops::rotate180(side), 180),
                (imageops::rotate270(side), 270),
            ] {
                let wanted = dark_corners(&turned);
                for effort in [Effort::Fast, Effort::Thorough] {
                    let case = format!("{name} {side_name} {turn} {effort:?}");
                    let codes = decode(&mut decoder(&[format], effort, Region::WHOLE), &turned);
                    assert_eq!(codes.len(), 1, "{case}: {codes:?}");
                    assert_eq!(codes[0].raw_value, text, "{case}");
                    let points = &codes[0].points;
                    assert_eq!(points.len(), 4, "{case}: {points:?}");
                    for (point, corner) in points.iter().zip(wanted) {
                        assert!(
                            (point.x - corner.x).abs() <= 3.0 && (point.y - corner.y).abs() <= 3.0,
                            "{case}: {points:?}, wanted {wanted:?}"
                        );
                    }
                }
            }
        }
    }
}

/// The bytes of the binary codes in `tests/fixtures/generated`: a DER
/// header, a NUL, bytes over 127, a GS and a DEL, which no character set
/// reads as text.
const BINARY: [u8; 16] = [
    0x00, 0xff, 0x80, 0x30, 0x82, 0x01, 0x0a, 0x02, 0x82, 0x01, 0x01, 0x00, 0xc3, 0x28, 0x1d, 0x7f,
];

/// The GS1 codes' text: (01) a GTIN, (10) a batch, of varying length, so a
/// GS ends it, and (17) an expiry date.
const GS1: &str = "010950110153000310AB12\u{1d}17250101";

/// A code made in `tests/fixtures/generated` with libzint 2.15 (Python's
/// `zint-bindings` 1.2.2), as `zint --scale=6` makes it (`--scale=3` for
/// PDF417 and Code 128): what it holds, and how it was made.
struct Content {
    name: &'static str,
    format: BarcodeFormat,
    text: String,
    bytes: Vec<u8>,
    gs1: bool,
    sequence: Option<Sequence>,
}

fn content(name: &'static str, format: BarcodeFormat, text: &str, bytes: &[u8]) -> Content {
    Content {
        name,
        format,
        text: text.to_owned(),
        bytes: bytes.to_vec(),
        gs1: false,
        sequence: None,
    }
}

/// Each byte of `bytes` as the character of its number, as rxing reads
/// bytes without a character set.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn contents() -> Vec<Content> {
    let shift_jis = [
        0x82, 0xb1, 0x82, 0xf1, 0x82, 0xc9, 0x82, 0xbf, 0x82, 0xcd, 0x90, 0xa2, 0x8a, 0x45,
    ];
    let mixed = "ORDER 1234567890123456 ü€";
    vec![
        // `--binary`: bytes in byte mode, no ECI.
        content(
            "qr_code_binary",
            BarcodeFormat::QrCode,
            &latin1(&BINARY),
            &BINARY,
        ),
        // `--binary` of UTF-8: zint picks alphanumeric, numeric and byte
        // segments.
        content(
            "qr_code_mixed",
            BarcodeFormat::QrCode,
            mixed,
            mixed.as_bytes(),
        ),
        // `--binary` of Shift_JIS, in Kanji mode.
        content(
            "qr_code_shift_jis",
            BarcodeFormat::QrCode,
            "こんにちは世界",
            &shift_jis,
        ),
        // `--eci=26`: UTF-8, declared.
        content(
            "qr_code_utf8_eci",
            BarcodeFormat::QrCode,
            "你好 ✓",
            "你好 ✓".as_bytes(),
        ),
        // `--gs1`, FNC1 first.
        Content {
            gs1: true,
            ..content("qr_code_gs1", BarcodeFormat::QrCode, GS1, GS1.as_bytes())
        },
        // `--structapp=2,3,90`: the second of three, parity 90.
        Content {
            sequence: Some(Sequence::new(1, 3, 90)),
            ..content(
                "qr_code_part_2_of_3",
                BarcodeFormat::QrCode,
                "part two",
                b"part two",
            )
        },
        content(
            "data_matrix_binary",
            BarcodeFormat::DataMatrix,
            &latin1(&BINARY),
            &BINARY,
        ),
        Content {
            gs1: true,
            ..content(
                "data_matrix_gs1",
                BarcodeFormat::DataMatrix,
                GS1,
                GS1.as_bytes(),
            )
        },
        content(
            "aztec_binary",
            BarcodeFormat::Aztec,
            &latin1(&BINARY),
            &BINARY,
        ),
        content(
            "pdf417_binary",
            BarcodeFormat::Pdf417,
            &latin1(&BINARY),
            &BINARY,
        ),
        // `--barcode=gs1_128`.
        Content {
            gs1: true,
            ..content("code_128_gs1", BarcodeFormat::Code128, GS1, GS1.as_bytes())
        },
        // `qrencode`: text in byte mode, as most codes are.
        content(
            "qr_code",
            BarcodeFormat::QrCode,
            GENERATED[0].2,
            GENERATED[0].2.as_bytes(),
        ),
    ]
}

/// Each code reads as the bytes it holds, binary or text in any
/// character set, with its GS1 fields apart and its place among the codes
/// of one content, quickly read or thoroughly.
#[test]
fn a_code_reads_as_the_bytes_it_holds() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated");
    for wanted in contents() {
        // The formats of the features this build has.
        if !wanted.format.is_enabled() {
            continue;
        }
        let code = image::open(dir.join(format!("{}.png", wanted.name)))
            .unwrap()
            .to_luma8();
        for effort in [Effort::Fast, Effort::Thorough] {
            let case = format!("{} {effort:?}", wanted.name);
            let codes = decode(
                &mut decoder(&[wanted.format], effort, Region::WHOLE),
                &off_center(&code),
            );
            assert_eq!(codes.len(), 1, "{case}: {codes:?}");
            let read = &codes[0];
            assert_eq!(read.format, wanted.format, "{case}");
            assert_eq!(read.raw_value, wanted.text, "{case}");
            assert_eq!(read.bytes, wanted.bytes, "{case}");
            assert_eq!(read.gs1, wanted.gs1, "{case}");
            assert_eq!(read.sequence, wanted.sequence, "{case}");
        }
    }
}

/// The one ZXing photo only rxing's older QR reader reads does not read:
/// the decoder leaves that reader out (ADR 0014). Once rxing's QR reader
/// ported from zxing-cpp reads it, raise qrcode-4's least to 37 and drop
/// this test.
#[test]
fn a_qr_code_only_rxings_older_reader_reads_is_not_read() {
    let photo = photo("qrcode-4", "09.png");
    for effort in [Effort::Fast, Effort::Thorough] {
        let codes = decode(
            &mut decoder(&[BarcodeFormat::QrCode], effort, Region::WHOLE),
            &photo.pixels,
        );
        assert!(codes.is_empty(), "{effort:?}: {codes:?}");
    }
}

#[test]
fn formats_not_asked_for_are_not_read() {
    let photo = photo("qrcode-5", "01.png");
    for formats in [&[BarcodeFormat::Ean13][..], &[]] {
        let mut decoder = decoder(formats, Effort::Thorough, Region::WHOLE);
        assert!(
            decode(&mut decoder, &photo.pixels).is_empty(),
            "{formats:?}"
        );
    }
}

#[test]
#[cfg(not(feature = "linear"))]
fn formats_whose_feature_is_off_are_not_read() {
    assert!(!BarcodeFormat::Ean13.is_enabled());
    let photo = photo("ean13-3", "01.png");
    let mut decoder = decoder(&[BarcodeFormat::Ean13], Effort::Thorough, Region::WHOLE);
    assert!(decode(&mut decoder, &photo.pixels).is_empty());
}

#[test]
fn bytes_that_are_not_an_image_are_refused() {
    let bytes = [0u8; 12];
    assert_eq!(LumaImage::new(&bytes, 0, 3).unwrap_err(), ImageError::Empty);
    assert_eq!(
        LumaImage::with_row_stride(&bytes, 4, 3, 3).unwrap_err(),
        ImageError::RowStrideTooSmall {
            width: 4,
            row_stride: 3
        }
    );
    assert_eq!(
        LumaImage::new(&bytes, 4, 4).unwrap_err(),
        ImageError::TooShort {
            needed: 16,
            len: 12
        }
    );
    // The last row needs only its own pixels.
    assert!(LumaImage::with_row_stride(&bytes, 2, 3, 5).is_ok());
    assert_eq!(
        LumaImage::with_row_stride(&bytes, 3, 3, 5).unwrap_err(),
        ImageError::TooShort {
            needed: 13,
            len: 12
        }
    );
}

/// `try_decode` reads what `decode` reads, and an image without a code is
/// no error: it holds none.
#[test]
fn try_decode_reads_as_decode_does() {
    let pixels = image::open(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated/qr_code.png"),
    )
    .unwrap()
    .to_luma8();
    let image = LumaImage::new(pixels.as_raw(), pixels.width(), pixels.height()).unwrap();
    let mut decoder = Decoder::new(DecoderOptions::default());
    let tried = decoder.try_decode(&image).unwrap();
    assert_eq!(tried.len(), 1);
    assert_eq!(tried, decoder.decode(&image));

    let blank = vec![128u8; 64 * 64];
    let blank = LumaImage::new(&blank, 64, 64).unwrap();
    assert_eq!(decoder.try_decode(&blank), Ok(Vec::new()));
}
