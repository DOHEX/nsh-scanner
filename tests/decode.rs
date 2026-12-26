use std::path::{Path, PathBuf};

use image::{GrayImage, imageops};
#[cfg(any(feature = "qr", feature = "linear"))]
use nsh_scanner::Rotation;
use nsh_scanner::{
    BarcodeFormat, Decoder, DecoderOptions, DetectedBarcode, Effort, ImageError, LumaImage, Point,
    Region, Sequence,
};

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

fn decode(decoder: &mut Decoder, pixels: &GrayImage) -> Vec<DetectedBarcode> {
    let image = LumaImage::new(pixels.as_raw(), pixels.width(), pixels.height()).unwrap();
    decoder.decode(&image)
}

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

#[test]
fn photos_of_qr_codes_read_as_their_text() {
    if !cfg!(feature = "qr") {
        assert!(!BarcodeFormat::QrCode.is_enabled());
        assert_eq!(reads("qrcode-5", BarcodeFormat::QrCode, Effort::Fast), 0);
        return;
    }
    read_at_least(&[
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

#[cfg(any(feature = "qr", feature = "linear"))]
fn stored(upright: &GrayImage, rotation: Rotation) -> GrayImage {
    match rotation {
        Rotation::Upright => upright.clone(),
        Rotation::Clockwise90 => imageops::rotate270(upright),
        Rotation::Clockwise180 => imageops::rotate180(upright),
        Rotation::Clockwise270 => imageops::rotate90(upright),
        _ => unreachable!(),
    }
}

#[cfg(any(feature = "qr", feature = "linear"))]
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

#[cfg(feature = "qr")]
const ROTATIONS: [Rotation; 4] = [
    Rotation::Upright,
    Rotation::Clockwise90,
    Rotation::Clockwise180,
    Rotation::Clockwise270,
];

#[cfg(feature = "qr")]
#[test]
fn a_frame_stored_in_any_rotation_reads_as_the_upright_image() {
    let photo = photo("qrcode-5", "01.png");
    let mut decoder = decoder(&[BarcodeFormat::QrCode], Effort::Fast, Region::WHOLE);
    let upright = decode(&mut decoder, &photo.pixels);
    assert_eq!(upright.len(), 1);
    assert_eq!(upright[0].raw_value, photo.text);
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
    assert_eq!(upright[0].points.len(), 2, "{:?}", upright[0].points);
    let sensor = stored(&photo.pixels, Rotation::Clockwise90);
    assert!(decode(&mut decoder, &sensor).is_empty());
    assert_eq!(
        decode_stored(&mut decoder, &photo.pixels, Rotation::Clockwise90),
        upright
    );
}

#[cfg(feature = "qr")]
#[test]
fn a_region_reads_only_its_pixels_and_places_codes_in_the_whole_image() {
    let photo = photo("qrcode-5", "01.png");
    assert_eq!((photo.pixels.width(), photo.pixels.height()), (240, 240));
    let alone = decode(
        &mut decoder(&[BarcodeFormat::QrCode], Effort::Fast, Region::WHOLE),
        &photo.pixels,
    );
    assert_eq!(alone.len(), 1);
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

#[cfg(feature = "qr")]
#[test]
fn rows_with_padding_read_as_packed_rows() {
    let photo = photo("qrcode-5", "01.png");
    let mut decoder = decoder(&[BarcodeFormat::QrCode], Effort::Fast, Region::WHOLE);
    let (width, height) = (photo.pixels.width(), photo.pixels.height());
    let (w, h) = (width as usize, height as usize);
    let stride = w + 16;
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

#[cfg(feature = "qr")]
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

#[cfg(any(feature = "qr", feature = "linear"))]
fn texts(codes: &[DetectedBarcode]) -> Vec<&str> {
    let mut texts: Vec<&str> = codes.iter().map(|c| c.raw_value.as_str()).collect();
    texts.sort();
    texts
}

#[test]
#[cfg(all(feature = "qr", feature = "linear"))]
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

#[cfg(feature = "qr")]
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
    let lefts: Vec<f32> = codes.iter().map(|c| c.bounding_box.x).collect();
    assert!(
        lefts.iter().any(|&x| x < 280.0) && lefts.iter().any(|&x| x >= 320.0),
        "{lefts:?}"
    );
}

fn generated_image(name: &str) -> GrayImage {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated");
    image::open(dir.join(format!("{name}.png")))
        .unwrap()
        .to_luma8()
}

const QR_URL: &str =
    "https://github.com/DOHEX/nsh-scanner/blob/main/README.md#scannerview-points-order";
const GENERATED: [(BarcodeFormat, &str, &str); 4] = [
    (BarcodeFormat::QrCode, "qr_code", QR_URL),
    (
        BarcodeFormat::DataMatrix,
        "data_matrix",
        "nsh-scanner data matrix",
    ),
    (BarcodeFormat::Aztec, "aztec", "nsh-scanner aztec"),
    (BarcodeFormat::Pdf417, "pdf417", "nsh-scanner pdf417"),
];

fn off_center(code: &GrayImage) -> GrayImage {
    let mut image = GrayImage::from_pixel(code.width() + 160, code.height() + 88, [255].into());
    imageops::overlay(&mut image, code, 40, 16);
    image
}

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

#[test]
fn a_2d_codes_points_are_its_corners_clockwise_from_the_top_left() {
    for (format, name, text) in GENERATED {
        if !format.is_enabled() {
            continue;
        }
        let code = generated_image(name);
        let plain = off_center(&code);
        let mirrored = imageops::flip_horizontal(&plain);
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

const BINARY: [u8; 16] = [
    0x00, 0xff, 0x80, 0x30, 0x82, 0x01, 0x0a, 0x02, 0x82, 0x01, 0x01, 0x00, 0xc3, 0x28, 0x1d, 0x7f,
];

const GS1: &str = "010950110153000310AB12\u{1d}17250101";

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

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn contents() -> Vec<Content> {
    let shift_jis = [
        0x82, 0xb1, 0x82, 0xf1, 0x82, 0xc9, 0x82, 0xbf, 0x82, 0xcd, 0x90, 0xa2, 0x8a, 0x45,
    ];
    let mixed = "ORDER 1234567890123456 ü€";
    vec![
        content(
            "qr_code_binary",
            BarcodeFormat::QrCode,
            &latin1(&BINARY),
            &BINARY,
        ),
        content(
            "qr_code_mixed",
            BarcodeFormat::QrCode,
            mixed,
            mixed.as_bytes(),
        ),
        content(
            "qr_code_shift_jis",
            BarcodeFormat::QrCode,
            "こんにちは世界",
            &shift_jis,
        ),
        content(
            "qr_code_utf8_eci",
            BarcodeFormat::QrCode,
            "你好 ✓",
            "你好 ✓".as_bytes(),
        ),
        Content {
            gs1: true,
            ..content("qr_code_gs1", BarcodeFormat::QrCode, GS1, GS1.as_bytes())
        },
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
        Content {
            gs1: true,
            ..content("code_128_gs1", BarcodeFormat::Code128, GS1, GS1.as_bytes())
        },
        content("qr_code", BarcodeFormat::QrCode, QR_URL, QR_URL.as_bytes()),
    ]
}

#[test]
fn a_code_reads_as_the_bytes_it_holds() {
    for wanted in contents() {
        if !wanted.format.is_enabled() {
            continue;
        }
        let code = generated_image(wanted.name);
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

#[cfg(feature = "qr")]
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
    assert!(LumaImage::with_row_stride(&bytes, 2, 3, 5).is_ok());
    assert_eq!(
        LumaImage::with_row_stride(&bytes, 3, 3, 5).unwrap_err(),
        ImageError::TooShort {
            needed: 13,
            len: 12
        }
    );
}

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
    assert_eq!(tried.len(), usize::from(cfg!(feature = "qr")));
    assert_eq!(tried, decoder.decode(&image));

    let blank = vec![128u8; 64 * 64];
    let blank = LumaImage::new(&blank, 64, 64).unwrap();
    assert_eq!(decoder.try_decode(&blank), Ok(Vec::new()));
}

#[cfg(feature = "linear")]
#[test]
fn code_39_decodes_full_ascii_only_when_requested() {
    for (name, literal) in [("1.png", "E+X+T+E+N+D+E+D /A%J/J/C"), ("2.png", "12+A+B")] {
        let photo = photo("code39-2", name);
        for effort in [Effort::Fast, Effort::Thorough] {
            let options = DecoderOptions::default()
                .with_formats([BarcodeFormat::Code39])
                .with_effort(effort);
            let plain = decode(&mut Decoder::new(options.clone()), &photo.pixels);
            assert_eq!(texts(&plain), [literal]);
            assert_eq!(plain[0].bytes, literal.as_bytes());
            let mut extended = Decoder::new(options.with_code39_extended(true));
            let codes = decode(&mut extended, &photo.pixels);
            assert_eq!(texts(&codes), [photo.text.as_str()]);
            assert_eq!(codes[0].bytes, photo.text.as_bytes());
            assert_eq!(codes[0].format, BarcodeFormat::Code39);
            assert_eq!(codes[0].points, plain[0].points);
        }
    }
}

#[cfg(feature = "linear")]
#[test]
fn code_39_full_ascii_reads_every_byte_including_nul_and_del() {
    let mut decoder = Decoder::new(
        DecoderOptions::default()
            .with_formats([BarcodeFormat::Code39])
            .with_code39_extended(true),
    );
    for start in [0, 32, 64, 96] {
        let pixels = generated_image(&format!("code_39_ascii_{start}"));
        let codes = decode(&mut decoder, &pixels);
        assert_eq!(codes.len(), 1, "ASCII from {start}");
        let expected: Vec<u8> = (start..start + 32).collect();
        assert_eq!(codes[0].bytes, expected);
        assert_eq!(codes[0].raw_value.as_bytes(), expected);
    }
}

#[cfg(all(feature = "linear", feature = "qr"))]
#[test]
fn invalid_code_39_pairs_drop_only_the_linear_code_in_extended_mode() {
    let qr = generated_image("qr_code");
    for (name, literal) in [("price", "$10"), ("percent", "50%")] {
        let code = generated_image(&format!("code_39_{name}"));
        let frame = side_by_side(&code, &qr);
        let options =
            DecoderOptions::default().with_formats([BarcodeFormat::Code39, BarcodeFormat::QrCode]);
        let plain = decode(&mut Decoder::new(options.clone()), &frame);
        assert_eq!(texts(&plain), [literal, QR_URL]);
        let extended = decode(
            &mut Decoder::new(options.with_code39_extended(true)),
            &frame,
        );
        assert_eq!(texts(&extended), [QR_URL]);
    }
}
