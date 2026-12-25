use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

use nsh_camera_kit::{Authorization, Camera};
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

pub(crate) fn access_from_authorization(auth: Authorization) -> CameraAccess {
    match auth {
        Authorization::Granted => CameraAccess::Granted,
        Authorization::NotDetermined => CameraAccess::NotDetermined,
        Authorization::Denied | Authorization::Restricted => CameraAccess::Denied,
        Authorization::Undeclared => CameraAccess::Undeclared,
        _ => CameraAccess::Unavailable,
    }
}

fn poll_immediate<F: Future>(future: F) -> Option<F::Output> {
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    match pin!(future).poll(&mut cx) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

/// The camera, for scanning.
#[module]
pub struct Scanner;

#[module]
impl Scanner {
    /// Resolves with whether there is a camera `ScannerView` scans with.
    /// Headless runs answer from the fake camera, as all three functions do.
    pub async fn available() -> bool {
        match fake::installed() {
            Some(fake) => fake.access() != CameraAccess::Unavailable,
            None => Camera::available().await,
        }
    }

    /// What the user lets the app do with the camera now:
    /// `"granted"`, `"notDetermined"`, `"denied"`, `"unavailable"`
    /// (no camera to scan with) or `"undeclared"` (the app does not
    /// declare the camera's permission). Asks the user nothing.
    pub fn access() -> CameraAccess {
        fake::installed().map_or_else(
            || {
                poll_immediate(Camera::authorization())
                    .map_or(CameraAccess::Unavailable, access_from_authorization)
            },
            |fake| fake.access(),
        )
    }

    /// Asks the user to let the app use the camera with the system's
    /// prompt, when it can still ask, and resolves with what the user
    /// allows; resolves at once otherwise. `ScannerView` asks by itself
    /// when it starts; ask before to explain first why the app scans.
    pub async fn request_access() -> CameraAccess {
        match fake::installed() {
            Some(fake) => fake.ask(),
            None => access_from_authorization(Camera::request_authorization().await),
        }
    }
}
