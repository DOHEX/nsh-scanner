use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use image::{GrayImage, Luma, imageops};
use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, Effort, LumaImage, Region, Rotation};

const VIEW: (u32, u32) = (720, 1280);
const SCAN_AREA: Region = Region::new(0.1, 0.28, 0.8, 0.44);
const RUNS: usize = 3;

const COMMON: [BarcodeFormat; 7] = [
    BarcodeFormat::QrCode,
    BarcodeFormat::Ean13,
    BarcodeFormat::Ean8,
    BarcodeFormat::UpcA,
    BarcodeFormat::UpcE,
    BarcodeFormat::Code128,
    BarcodeFormat::Code39,
];

struct Set {
    name: &'static str,
    format: BarcodeFormat,
    frames: Vec<(GrayImage, Option<String>)>,
}

fn main() {
    let root = std::env::args().nth(1).map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zxing"),
        PathBuf::from,
    );
    let qr: Vec<_> = ["qrcode-4", "qrcode-5"]
        .iter()
        .flat_map(|set| photos(&root.join(set)))
        .collect();
    let sets = [
        Set {
            name: "QR, code ~1/3 of the width",
            format: BarcodeFormat::QrCode,
            frames: frames(&qr, 2),
        },
        Set {
            name: "QR, code ~1/6 of the width",
            format: BarcodeFormat::QrCode,
            frames: frames(&qr, 1),
        },
        Set {
            name: "EAN-13, code ~1/3 of the width",
            format: BarcodeFormat::Ean13,
            frames: frames(&photos(&root.join("ean13-3")), 2),
        },
        Set {
            name: "no code",
            format: BarcodeFormat::QrCode,
            frames: (0..20).map(|seed| (stored(&view(seed)), None)).collect(),
        },
    ];

    println!("| frames | formats | effort | read | median | p90 | max |");
    println!("|---|---|---|---|---|---|---|");
    for set in &sets {
        let own = [set.format];
        for (formats, effort, region, label) in [
            (&own[..], Effort::Fast, Region::WHOLE, "own, whole frame"),
            (&own[..], Effort::Fast, SCAN_AREA, "own, scan area"),
            (&COMMON[..], Effort::Fast, SCAN_AREA, "common 7, scan area"),
            (&own[..], Effort::Thorough, SCAN_AREA, "own, scan area"),
        ] {
            let mut options = DecoderOptions::default();
            options.formats = formats.to_vec();
            options.effort = effort;
            options.region = region;
            let (read, mut times) = run(&mut Decoder::new(options), &set.frames);
            times.sort();
            let ms = |d: Duration| format!("{:.1} ms", d.as_secs_f64() * 1000.0);
            println!(
                "| {} | {label} | {effort:?} | {read}/{} | {} | {} | {} |",
                set.name,
                set.frames.iter().filter(|(_, text)| text.is_some()).count(),
                ms(times[times.len() / 2]),
                ms(times[times.len() * 9 / 10]),
                ms(times[times.len() - 1]),
            );
        }
    }
}

fn run(decoder: &mut Decoder, frames: &[(GrayImage, Option<String>)]) -> (usize, Vec<Duration>) {
    let mut read = 0;
    let mut times = Vec::with_capacity(frames.len() * RUNS);
    for (pixels, text) in frames {
        let image = LumaImage::new(pixels.as_raw(), pixels.width(), pixels.height())
            .unwrap()
            .rotated(Rotation::Clockwise90);
        for run in 0..RUNS {
            let start = Instant::now();
            let codes = decoder.decode(&image);
            times.push(start.elapsed());
            if run == 0
                && let (Some(code), Some(text)) = (codes.first(), text)
                && &code.raw_value == text
            {
                read += 1;
            }
        }
    }
    (read, times)
}

fn photos(dir: &Path) -> Vec<(GrayImage, String)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(path.with_extension("txt")).unwrap();
            (image::open(&path).unwrap().to_luma8(), text)
        })
        .collect()
}

fn frames(photos: &[(GrayImage, String)], scale: u32) -> Vec<(GrayImage, Option<String>)> {
    photos
        .iter()
        .enumerate()
        .map(|(i, (photo, text))| {
            let (w, h) = (photo.width() * scale, photo.height() * scale);
            let photo = imageops::resize(photo, w, h, imageops::FilterType::Triangle);
            let mut view = view(i as u64);
            let (x, y) = ((VIEW.0 - w) / 2, (VIEW.1 - h) / 2);
            imageops::replace(&mut view, &photo, i64::from(x), i64::from(y));
            (stored(&view), Some(text.clone()))
        })
        .collect()
}

fn view(seed: u64) -> GrayImage {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as u32
    };
    let blobs: Vec<(f32, f32, f32, f32)> = (0..12)
        .map(|_| {
            (
                (next() % VIEW.0) as f32,
                (next() % VIEW.1) as f32,
                40.0 + (next() % 160) as f32,
                (next() % 120) as f32 - 60.0,
            )
        })
        .collect();
    GrayImage::from_fn(VIEW.0, VIEW.1, |x, y| {
        let mut v = 90.0 + 80.0 * (x + y) as f32 / (VIEW.0 + VIEW.1) as f32;
        for &(bx, by, r, shade) in &blobs {
            let d = ((x as f32 - bx).powi(2) + (y as f32 - by).powi(2)).sqrt();
            if d < r {
                v += shade * (1.0 - d / r);
            }
        }
        v += (next() % 25) as f32 - 12.0;
        Luma([v.clamp(0.0, 255.0) as u8])
    })
}

fn stored(view: &GrayImage) -> GrayImage {
    imageops::rotate270(view)
}
