//! Barcode and QR code scanning for Native Shell (NSH) apps, as an nshm.
//!
//! [`ScannerView`] shows the camera's live view in the layout and reports
//! each code that comes into view; [`Scanner`] says whether there is a
//! camera and whether the user lets the app use it. TSX imports both from
//! `nsh-scanner`:
//!
//! ```tsx
//! import { ScanArea, ScannerView } from "nsh-scanner";
//!
//! <ScannerView
//!   class="flex-1 items-center justify-center"
//!   formats={["qr_code", "ean_13"]}
//!   onScan={({ codes }) => open(codes[0].rawValue)}
//! >
//!   <ScanArea class="size-64" maskClass="bg-black/50" />
//! </ScannerView>
//! ```
//!
//! The library draws nothing: the [`ScanArea`] is where codes are read,
//! and its mask, the frame's corners and the highlights of codes are the
//! app's classes and views.
//!
//! Under them is the decoding core, the same on every platform: a
//! [`Decoder`] reads the codes in a grayscale image ([`LumaImage`]), such
//! as the luminance plane of a camera frame, turned upright by the image's
//! [`Rotation`] and read only within a [`Region`]. What it finds
//! ([`DetectedBarcode`]) is placed in the upright image's pixels.
//!
//! ```
//! use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, LumaImage, Region, Rotation};
//!
//! // A camera's 1280 × 720 luminance plane, upright once turned a quarter.
//! let frame = vec![128u8; 1280 * 720];
//! let image = LumaImage::new(&frame, 1280, 720)
//!     .unwrap()
//!     .rotated(Rotation::Clockwise90);
//! let mut decoder = Decoder::new(
//!     DecoderOptions::default()
//!         .with_formats([BarcodeFormat::QrCode, BarcodeFormat::Ean13])
//!         .with_region(Region::new(0.1, 0.3, 0.8, 0.4)),
//! );
//! assert!(decoder.decode(&image).is_empty());
//! ```

mod decode;
mod facing;
mod fake;
mod format;
mod geometry;
mod image;
mod module;
// How iOS's frames stand: on iOS, and in the tests.
#[cfg(any(target_os = "ios", test))]
mod orientation;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod picture;
// The camera's frames to codes: on the platforms whose ScannerView runs a
// camera, and in the tests.
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod pipeline;
// Logs of what may fail on every frame.
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod throttle;
mod view;
mod wire;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod ios;

use nsh_core::prelude::*;

pub use crate::{
    decode::{DecodeError, Decoder, DecoderOptions, DetectedBarcode, Effort},
    facing::CameraFacing,
    format::BarcodeFormat,
    geometry::{Point, Rect, Region},
    image::{ImageError, LumaImage, Rotation},
    module::{CameraAccess, Scanner},
    view::{
        BUSY, DENIED, FAILED, ScanArea, ScanAreaElement, ScanAreaProps, ScannerView,
        ScannerViewElement, ScannerViewEvent, ScannerViewProps, UNAVAILABLE, UNDECLARED, scan_area,
        scanner_view,
    },
};

#[native_module("nsh-scanner")]
fn native(registry: &mut Registry) {
    registry.register::<ScannerView>();
    registry.register::<ScanArea>();
    // The camera of headless runs, which only the headless driver
    // installs.
    registry
        .module::<Scanner>()
        .fake(fake::NAME, std::sync::Arc::new(fake::FakeCamera::default()));
}

/// The camera's view on Android, for the views of the hosts nsh builds
/// for the app.
#[native_components(android)]
fn components(components: &nsh::Components) {
    android::register(components);
}

/// The camera's view on iOS, for the hosts nsh builds for the app.
#[native_components(ios)]
fn ios_components(components: &nsh_platform_ios::Components) {
    ios::register(components);
}
