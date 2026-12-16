//! [`Scanner`]: whether there is a camera to scan with, and whether the
//! user lets the app use it.

use nsh_core::prelude::*;

use crate::fake;

/// What the user lets the app do with the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PropEnum)]
#[non_exhaustive]
pub enum CameraAccess {
    /// The app may use the camera.
    Granted,
    /// The user was not asked yet, or may be asked again: asking shows
    /// the system's prompt.
    NotDetermined,
    /// The user does not let the app use the camera; only the system's
    /// settings change that.
    Denied,
    /// There is no camera to scan with here.
    #[default]
    Unavailable,
    /// The app does not declare the camera's permission, so the system
    /// never lets it use the camera: a mistake in how the app was built,
    /// not the user's answer. `ScannerView` reports it as
    /// `ERR_PERMISSION_UNDECLARED`.
    Undeclared,
}

/// The camera, for scanning.
#[module]
pub struct Scanner;

#[module]
impl Scanner {
    /// Resolves with whether there is a camera `ScannerView` scans with:
    /// on Android devices with a camera, and iPhones and iPads; not in
    /// the iOS simulator, on Mac Catalyst, the desktops or the web, where
    /// `ScannerView` reports
    /// `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`. Headless runs answer from
    /// the fake camera, as all three functions do.
    pub async fn available() -> bool {
        match fake::installed() {
            Some(fake) => fake.access() != CameraAccess::Unavailable,
            None => platform::available(),
        }
    }

    /// What the user lets the app do with the camera now:
    /// `"granted"`, `"notDetermined"`, `"denied"`, `"unavailable"`
    /// (no camera to scan with) or `"undeclared"` (the app does not
    /// declare the camera's permission). Asks the user nothing.
    pub fn access() -> CameraAccess {
        fake::installed().map_or_else(platform::access, |fake| fake.access())
    }

    /// Asks the user to let the app use the camera with the system's
    /// prompt, when it can still ask, and resolves with what the user
    /// allows; resolves at once otherwise. `ScannerView` asks by itself
    /// when it starts; ask before to explain first why the app scans.
    pub async fn request_access() -> CameraAccess {
        match fake::installed() {
            Some(fake) => fake.ask(),
            None => platform::request_access().await,
        }
    }
}

#[cfg(target_os = "android")]
use crate::android as platform;
#[cfg(target_os = "ios")]
use crate::ios as platform;

/// Where there is no camera to scan with.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod platform {
    use super::CameraAccess;

    pub(crate) fn available() -> bool {
        false
    }

    pub(crate) fn access() -> CameraAccess {
        CameraAccess::Unavailable
    }

    pub(crate) async fn request_access() -> CameraAccess {
        CameraAccess::Unavailable
    }
}
