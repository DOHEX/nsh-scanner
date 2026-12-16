//! The decoder on whatever a caller may give it: any image size, row
//! padding, turn and region (empty, outside the image, negative, not a
//! number), with every format at either effort. It never panics, and what
//! it finds lies within the upright image.

use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, Effort, LumaImage, Region, Rotation};
use proptest::prelude::*;

const ALL_FORMATS: [BarcodeFormat; 13] = [
    BarcodeFormat::Aztec,
    BarcodeFormat::Code128,
    BarcodeFormat::Code39,
    BarcodeFormat::Code93,
    BarcodeFormat::Codabar,
    BarcodeFormat::DataMatrix,
    BarcodeFormat::Ean13,
    BarcodeFormat::Ean8,
    BarcodeFormat::Itf,
    BarcodeFormat::Pdf417,
    BarcodeFormat::QrCode,
    BarcodeFormat::UpcA,
    BarcodeFormat::UpcE,
];

/// A region's edge or size: mostly near the image, sometimes far out of
/// it, or no number at all.
fn fraction() -> impl Strategy<Value = f32> {
    prop_oneof![
        8 => -0.5f32..1.5,
        1 => any::<f32>(),
        1 => prop_oneof![
            Just(f32::NAN),
            Just(f32::INFINITY),
            Just(f32::NEG_INFINITY),
            Just(-0.0),
            Just(f32::MIN_POSITIVE),
            Just(f32::MAX),
        ],
    ]
}

fn rotation() -> impl Strategy<Value = Rotation> {
    prop_oneof![
        Just(Rotation::Upright),
        Just(Rotation::Clockwise90),
        Just(Rotation::Clockwise180),
        Just(Rotation::Clockwise270),
    ]
}

/// An image's width, height, row stride and bytes: noise, or blocks of
/// black and white the readers' detectors take for parts of codes.
fn image() -> impl Strategy<Value = (u32, u32, usize, Vec<u8>)> {
    (1u32..48, 1u32..48, 0usize..4, 1usize..6).prop_flat_map(|(width, height, padding, block)| {
        let stride = width as usize + padding;
        // The last row may end at its last pixel.
        let len = (height as usize - 1) * stride + width as usize;
        let noise = prop::collection::vec(any::<u8>(), len).boxed();
        let blocks = prop::collection::vec(any::<bool>(), len.div_ceil(block))
            .prop_map(move |dark| {
                (0..len)
                    .map(|i| if dark[i / block] { 0 } else { 255 })
                    .collect()
            })
            .boxed();
        (
            Just(width),
            Just(height),
            Just(stride),
            prop_oneof![noise, blocks],
        )
    })
}

proptest! {
    #[test]
    fn any_image_turn_and_region_decodes_within_the_upright_image(
        (width, height, stride, pixels) in image(),
        rotation in rotation(),
        (x, y, w, h) in (fraction(), fraction(), fraction(), fraction()),
        thorough in any::<bool>(),
    ) {
        let image = LumaImage::with_row_stride(&pixels, width, height, stride)
            .unwrap()
            .rotated(rotation);
        let effort = if thorough { Effort::Thorough } else { Effort::Fast };
        let mut decoder = Decoder::new(
            DecoderOptions::default()
                .with_formats(ALL_FORMATS)
                .with_effort(effort)
                .with_region(Region::new(x, y, w, h)),
        );
        let (upright_width, upright_height) = image.upright_size();
        // Twice: the second image reads with the buffers the first left.
        for _ in 0..2 {
            for code in decoder.decode(&image) {
                for point in &code.points {
                    prop_assert!(
                        (0.0..=upright_width as f32).contains(&point.x)
                            && (0.0..=upright_height as f32).contains(&point.y),
                        "{code:?} lies outside the {upright_width} × {upright_height} image"
                    );
                }
            }
        }
    }
}
