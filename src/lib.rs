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
//! # Install
//!
//! An NSH app adds the crate with `nsh add nsh-scanner`, which puts it in
//! the app's `nsh.json`; a Rust app adds it to its `Cargo.toml`. Both
//! choose its formats there:
//!
//! ```json
//! {
//!   "dependencies": {
//!     "nsh-scanner": { "version": "^0.1.0", "features": ["linear"] }
//!   }
//! }
//! ```
//!
//! # Formats
//!
//! Each group of formats is a Cargo feature, so an app carries only the
//! readers it uses. Only `qr` is on by default.
//!
//! | Feature | Formats | Adds about |
//! |---|---|---|
//! | `qr` (default) | QR code | 440 KB |
//! | `linear` | EAN-13, EAN-8, UPC-A, UPC-E, Code 128, Code 39, Code 93, Codabar, ITF | 140 KB |
//! | `2d` | Aztec, Data Matrix, PDF417 | 410 KB |
//!
//! The sizes are what each adds to a stripped, LTO-built library. Every
//! [`BarcodeFormat`] exists whatever the features: a format whose feature
//! is off is still a valid name in `formats`, but reads nothing, and the
//! decoder logs a warning naming the feature.
//! [`BarcodeFormat::feature`] and [`BarcodeFormat::is_enabled`] tell it.
//!
//! # Platforms and permissions
//!
//! | Platform | [`ScannerView`] |
//! |---|---|
//! | Android (API 26+) | The back or front camera (Camera2) |
//! | iOS (15+) | The back or front wide-angle camera (AVFoundation); not the simulator or Mac Catalyst |
//! | Desktop, web | Its children only; [`UNAVAILABLE`] while active |
//! | `nsh test` | A fake camera that tests control |
//!
//! The API is the same on every platform, so these docs, built for
//! Linux, are those of Android and iOS too.
//!
//! The app declares nothing itself: `nsh` reads this crate's metadata,
//! which declares Android's `CAMERA` permission and adds
//! `NSCameraUsageDescription` to the iOS app's `Info.plist`. To word the
//! prompt iOS shows, set the key in the app's `nsh.json`, where it wins
//! over the crate's:
//!
//! ```json
//! {
//!   "ios": {
//!     "infoPlist": {
//!       "NSCameraUsageDescription": "Scan the QR code on your ticket."
//!     }
//!   }
//! }
//! ```
//!
//! [`ScannerView`] asks the user for the camera when it starts;
//! [`Scanner`]'s `requestAccess()` asks earlier, so the app can first
//! explain why it scans. An app whose build lacks the permission gets
//! [`CameraAccess::Undeclared`] and the error [`UNDECLARED`], never the
//! system ending it.
//!
//! # Decoding in Rust
//!
//! Under the views is the decoding core, the same on every platform: a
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
