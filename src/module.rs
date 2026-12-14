//! [`Scanner`]: whether there is a camera to scan with, and whether the
//! user lets the app use it.

use nsh_core::prelude::*;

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
}

/// The camera, for scanning.
#[module]
pub struct Scanner;

#[module]
impl Scanner {
    /// Resolves with whether there is a camera `ScannerView` scans with:
    /// on Android devices with a camera; not on iOS (for now), the
    /// desktops, the web or headless runs, where `ScannerView` reports
    /// `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`.
    pub async fn available() -> bool {
        platform::available()
    }

    /// What the user lets the app do with the camera now:
    /// `"granted"`, `"notDetermined"`, `"denied"` or `"unavailable"`
    /// (no camera to scan with). Asks the user nothing.
    pub fn access() -> CameraAccess {
        platform::access()
    }

    /// Asks the user to let the app use the camera with the system's
    /// prompt, when it can still ask, and resolves with what the user
    /// allows; resolves at once otherwise. `ScannerView` asks by itself
    /// when it starts; ask before to explain first why the app scans.
    pub async fn request_access() -> CameraAccess {
        platform::request_access().await
    }
}

#[cfg(target_os = "android")]
use crate::android as platform;

/// Where there is no camera to scan with.
#[cfg(not(target_os = "android"))]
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
