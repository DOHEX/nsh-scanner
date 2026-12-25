#![doc = include_str!("../README.md")]
mod decode;
mod facing;
mod fake;
mod format;
mod geometry;
mod image;
mod module;
mod pipeline;
mod view;
mod wire;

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
    nsh_camera_kit::register_android_components(components);
}

#[native_components(ios)]
fn ios_components(components: &nsh_platform_ios::Components) {
    nsh_camera_kit::register_ios_components(components);
}

#[native_components(linux)]
fn linux_components(components: &nsh_platform_linux::Components) {
    nsh_camera_kit::register_linux_components(components);
}

#[native_components(macos)]
fn macos_components(components: &nsh_platform_macos::Components) {
    nsh_camera_kit::register_macos_components(components);
}
