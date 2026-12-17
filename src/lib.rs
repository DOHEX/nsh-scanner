#![doc = include_str!("../README.md")]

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
    decode::{DecodeError, Decoder, DecoderOptions, DetectedBarcode, Effort, Sequence},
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
