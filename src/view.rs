//! [`ScannerView`]: the camera's live view, reading the codes in it.

use nsh_core::{
    JsonValue,
    element::{NativeEvent, codes, native},
    platform::{Lifecycle, Os},
    prelude::*,
};

use crate::{decode::DetectedBarcode, format::BarcodeFormat, geometry::Region, wire};

/// The native component of [`ScannerView`], which this crate registers on
/// Android.
pub const VIEW_COMPONENT: &str = "nsh-scanner/view";

/// The props of [`ScannerView`].
#[derive(Debug, Clone, PartialEq, Props)]
pub struct ScannerViewProps {
    /// Whether the camera runs (default true). It also stops while the
    /// app is in the background, and runs again when the app comes back.
    #[prop(default = true)]
    pub active: Prop<bool>,
    /// The formats read (default `["qr_code"]`). Each one costs time on
    /// every frame.
    #[prop(default = vec![BarcodeFormat::QrCode])]
    pub formats: Prop<Vec<BarcodeFormat>>,
    /// The part of the view read, in fractions of the view (default the
    /// whole view): the app's scan frame. Fewer pixels read faster.
    #[prop(default)]
    pub scan_area: Prop<Region>,
    /// What screen readers say of the view (`"Camera viewfinder"`).
    pub accessibility_label: Prop<Option<SharedString>>,
}

/// The events of a [`ScannerView`].
#[derive(Debug, Clone, PartialEq, Event)]
pub enum ScannerViewEvent {
    /// Codes came into view: those read in a frame that were not in view
    /// the moment before. A code staying in view is reported once; out of
    /// view for a second, or after the camera started again, it is new.
    /// Each is placed in the view's points.
    Scan {
        /// The codes, each with its text, format and place in the view.
        codes: Vec<DetectedBarcode>,
    },
    /// The camera did not start, or stopped. It tries again when `active`
    /// turns true again, or the app comes back from the background.
    Error {
        /// `"EACCES"` (the user does not let the app use the camera: only
        /// the system's settings change that), `"EBUSY"` (another app has
        /// the camera), `"EIO"` (the camera failed) or
        /// `"ERR_FEATURE_UNAVAILABLE_ON_PLATFORM"` (no camera to scan with
        /// here).
        code: String,
        /// What went wrong, in words.
        message: String,
    },
}

/// Whether the platform has the scanner's native view.
pub(crate) fn scans_here() -> bool {
    os() == Os::Android
}

/// The camera's live view, filling the element as a photo app's
/// viewfinder does (cut at the sides the element is narrower in), reading
/// the codes in its `scanArea` and reporting each that comes into view
/// (`onScan`). It draws nothing over the camera: the app draws its scan
/// frame over it. The camera runs while `active` and the app is in the
/// foreground; the system asks the user for it the first time. Where there
/// is no camera to scan with (iOS for now, the desktops, the web, headless
/// runs) it is an empty view of its size, reporting
/// `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` when active.
#[component]
pub fn ScannerView(props: ScannerViewProps, cx: Scope<ScannerViewEvent>) -> impl IntoElement {
    if !scans_here() {
        effect(move || {
            if props.active.get() {
                // After the element is in place, where its handler hears it.
                spawn(async move {
                    cx.emit(ScannerViewEvent::Error {
                        code: codes::UNAVAILABLE.into(),
                        message: "there is no camera to scan with here".into(),
                    });
                });
            }
        });
        return view()
            .optional_label(move || props.accessibility_label.get())
            .into_element();
    }
    native(VIEW_COMPONENT)
        .prop("running", move || {
            JsonValue::Bool(props.active.get() && lifecycle() != Lifecycle::Background)
        })
        .prop("formats", move || wire::formats_json(&props.formats.get()))
        .prop("scanArea", move || wire::region_json(props.scan_area.get()))
        .accessible(true)
        .optional_label(move || props.accessibility_label.get())
        .on_native_event(move |event: &NativeEvent| match &*event.name {
            "scan" => {
                let codes = wire::codes_of(&event.data);
                if !codes.is_empty() {
                    cx.emit(ScannerViewEvent::Scan { codes });
                }
            }
            "error" => cx.emit(ScannerViewEvent::Error {
                code: wire::text(&event.data, "code"),
                message: wire::text(&event.data, "message"),
            }),
            _ => {}
        })
        .into_element()
}
