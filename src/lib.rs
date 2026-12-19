#![doc = include_str!("../README.md")]
mod decode;
mod facing;
mod fake;
mod format;
mod geometry;
mod image;
mod module;
#[cfg(any(target_os = "ios", test))]
mod orientation;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod picture;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod pipeline;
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
    registry
        .module::<Scanner>()
        .fake(fake::NAME, std::sync::Arc::new(fake::FakeCamera::default()));
}

#[native_components(android)]
fn components(components: &nsh::Components) {
    android::register(components);
}

#[native_components(ios)]
fn ios_components(components: &nsh_platform_ios::Components) {
    ios::register(components);
}
