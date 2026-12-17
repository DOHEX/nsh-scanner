//! [`ScannerView`]: the camera's live view, reading the codes in it, with
//! the app's views over it; [`ScanArea`]: the part of it that is read.

use nsh_core::{
    JsonValue, Measurement,
    element::{ElementRef, NativeEvent, Style, codes, native},
    platform::{Lifecycle, Os},
    prelude::*,
};

use crate::{
    decode::DetectedBarcode, facing::CameraFacing, fake, format::BarcodeFormat, geometry::Region,
    wire,
};

/// The code of [`ScannerViewEvent::Error`] when the user does not let the
/// app use the camera (Node's `EACCES`: the OS refused). Only the system's
/// settings change that:
/// [`open_app_settings`](nsh_core::mobile::open_app_settings) takes the
/// user to the app's page there.
pub const DENIED: &str = "EACCES";

/// The code of [`ScannerViewEvent::Error`] when another app has the
/// camera.
pub const BUSY: &str = "EBUSY";

/// The code of [`ScannerViewEvent::Error`] when the camera failed.
pub const FAILED: &str = "EIO";

/// The code of [`ScannerViewEvent::Error`] when there is no camera to scan
/// with here, or none facing the way `facing` asks.
pub const UNAVAILABLE: &str = codes::UNAVAILABLE;

/// The code of [`ScannerViewEvent::Error`] when the app does not declare
/// the camera's permission: a mistake in how the app was built, which no
/// answer of the user's changes. `nsh` declares it from this crate's
/// metadata, so an app built by `nsh` does not see it.
pub const UNDECLARED: &str = "ERR_PERMISSION_UNDECLARED";

/// The native component of [`ScannerView`], which this crate registers on
/// Android and iOS.
pub(crate) const VIEW_COMPONENT: &str = "nsh-scanner/view";

/// The props of [`ScannerView`].
#[derive(Debug, Clone, PartialEq, Props)]
pub struct ScannerViewProps {
    /// Whether the camera runs (default true). It also stops while the
    /// app is in the background, and runs again when the app comes back.
    /// A paused view holds its frame meanwhile (`paused`).
    #[prop(default = true)]
    pub active: Prop<bool>,
    /// Whether the view holds a frame, reading nothing more (default
    /// false): while the app shows what was read, or asks which of the
    /// codes the user means. It holds the newest frame codes were read in,
    /// if they were read in the last half second (the frame the app most
    /// likely paused for), else the newest frame, shown as the scanner
    /// read it: a little softer than the live preview. `onPaused` then
    /// tells the codes in it. The camera stays open, so it goes on at
    /// once; then every code in view is reported again, the ones the app
    /// paused for too.
    ///
    /// `paused` is what the view shows, `active` whether the camera runs:
    /// the app sets them apart, in either order. A pause while the camera
    /// is stopped (not `active`, or the app in the background) holds the
    /// camera's last frame; only before the camera's first frame is there
    /// none to hold. While paused, the camera stops and runs again as
    /// `active` and the app's background say, under the frame held: it
    /// shows until the pause ends, and `onPaused` is told once all the
    /// same. Going on while the camera is stopped takes the frame away.
    #[prop(default = false)]
    pub paused: Prop<bool>,
    /// The formats read (default `["qr_code"]`). Each one costs time on
    /// every frame. Only QR codes are built in by default: the linear
    /// formats need the crate's `linear` feature, Aztec, Data Matrix and
    /// PDF417 its `2d` feature; without it a format reads nothing.
    #[prop(default = vec![BarcodeFormat::QrCode])]
    pub formats: Prop<Vec<BarcodeFormat>>,
    /// Whether the camera's light is on (default false), for codes in the
    /// dark. It lights while the camera runs, on a camera that has one:
    /// `onReady` tells whether it does (front cameras seldom do); without
    /// one it is left unlit, and nothing else changes.
    #[prop(default = false)]
    pub torch: Prop<bool>,
    /// How far the camera zooms in (default 1, none): 2 shows the middle
    /// half of the field, larger, for small or far codes. It goes no
    /// further than the camera does (`onReady`'s `maxZoom`), nor below 1.
    #[prop(default = 1.0)]
    pub zoom: Prop<f32>,
    /// Which camera scans (default `"back"`): `"front"` faces the user,
    /// its preview a mirror image, codes placed where it shows them. A
    /// change starts the camera anew (`onReady` again, every code new).
    /// A device without that camera reports
    /// `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` until it changes back.
    #[prop(default = CameraFacing::Back)]
    pub facing: Prop<CameraFacing>,
    /// Whether a tap on the camera focuses where it lands (default true),
    /// for a few seconds, then the camera focuses on its own again. Taps
    /// on the app's views over the camera stay theirs; a paused view
    /// focuses nothing.
    #[prop(default = true)]
    pub tap_to_focus: Prop<bool>,
    /// What screen readers say of the camera (`"Camera viewfinder"`).
    pub accessibility_label: Prop<Option<SharedString>>,
    /// The app's views over the camera, laid out by the view's `class` as
    /// a `View`'s children are, in the points codes are placed in. A
    /// [`ScanArea`] among them is the part read.
    pub children: Prop<Children>,
}

/// The props of [`ScanArea`].
#[derive(Debug, Clone, PartialEq, Props)]
pub struct ScanAreaProps {
    /// The Tailwind classes of the mask over the camera outside the area
    /// (`"bg-black/50"`); no mask when left out.
    pub mask_class: Prop<Option<SharedString>>,
    /// The style of the mask, over `maskClass`: its motion
    /// (`style={fade.style}`).
    #[prop(default)]
    pub mask_style: Prop<Style>,
    /// What the app draws in the area: its frame's corners, a scan line.
    pub children: Prop<Children>,
}

/// What a [`ScannerView`] shares with the [`ScanArea`] in it.
#[derive(Clone, Copy)]
struct Surface {
    /// The scanner's view.
    view: ElementRef,
    /// The view's width and height, 0 until it is laid out.
    size: Signal<(f32, f32)>,
    /// The area in the view, while one is, with its number: an area
    /// leaving clears only itself, not the one that came after it.
    area: Stored<Option<(u64, ElementRef)>>,
    /// The areas made in the view so far.
    areas: Stored<u64>,
    /// The part read: the area's place in the view, the whole without one.
    region: Signal<Region>,
    /// The measurements asked for, so an answer to an older one is left.
    asked: Stored<u64>,
}

impl Surface {
    fn new() -> Self {
        Self {
            view: element_ref(),
            size: signal((0.0, 0.0)),
            area: stored(None),
            areas: stored(0),
            region: signal(Region::WHOLE),
            asked: stored(0),
        }
    }

    /// Measures the area in the view again, after either was laid out.
    fn place(self) {
        let Some((_, area)) = self.area.get() else {
            return;
        };
        let asked = self.asked.with(|n| {
            *n += 1;
            *n
        });
        // Both asked before either is awaited: from the same layout.
        let (view, area) = (self.view.measure(), area.measure());
        spawn(async move {
            let (view, area) = (view.await, area.await);
            if self.asked.get() != asked {
                return;
            }
            if let (Some(view), Some(area)) = (view, area) {
                self.region.set(region_in(&view, &area));
            }
        });
    }
}

/// Where `area` is in `view`, in fractions of `view`: both measured in
/// the same root view, so their difference is the area's place in the
/// view, whatever views lie between.
fn region_in(view: &Measurement, area: &Measurement) -> Region {
    let (width, height) = (view.frame.size.width.0, view.frame.size.height.0);
    if width <= 0.0 || height <= 0.0 {
        return Region::new(0.0, 0.0, 0.0, 0.0);
    }
    Region::new(
        (area.page.x.0 - view.page.x.0) / width,
        (area.page.y.0 - view.page.y.0) / height,
        area.frame.size.width.0 / width,
        area.frame.size.height.0 / height,
    )
}

/// The events of a [`ScannerView`].
///
/// Later releases may add events, and fields to them: match with a
/// default arm, and with `..` in a variant's fields.
#[derive(Debug, Clone, PartialEq, Event)]
#[non_exhaustive]
pub enum ScannerViewEvent {
    /// Codes came into view: those read in a frame that were not in view
    /// the moment before. A code staying in view is reported once; out of
    /// view for a moment, after the camera started again or after a pause,
    /// it is new. Each is placed in the view's points.
    #[non_exhaustive]
    Scan {
        /// The codes, each with its text, format and place in the view.
        codes: Vec<DetectedBarcode>,
    },
    /// The camera runs and its preview shows its first frame: once for
    /// each start of the camera (`active` turning true, the app back from
    /// the background, after an error), and for a camera started while
    /// paused once the pause ends. Until the first, the view shows no
    /// picture: an app shows its own placeholder, and brings in what it
    /// draws over the camera here, and the controls the camera allows.
    #[non_exhaustive]
    Ready {
        /// Whether the camera has a light `torch` turns on.
        torch: bool,
        /// How far it zooms in (`zoom`'s most), 1 when it does not.
        max_zoom: f32,
    },
    /// The view holds a frame (`paused`): all the codes in it, none
    /// perhaps, placed where the held frame shows them; none when the view
    /// had no frame to hold. Told once for each pause, whether the camera
    /// stops or runs meanwhile. The frame may be a little later than the
    /// one `onScan` told of, the codes moved since: draw over the held
    /// frame from these, and from `onPausedLayout`'s once it tells.
    #[non_exhaustive]
    Paused {
        /// The codes, each with its text, format and place in the view.
        codes: Vec<DetectedBarcode>,
    },
    /// The paused view turned with the display or changed size, and shows
    /// the held frame anew: `onPaused`'s codes, placed where it shows them
    /// now. The pause goes on; only what is drawn over the frame moves.
    /// Not told when `onPaused` told no codes.
    #[non_exhaustive]
    PausedLayout {
        /// The codes, each with its text, format and place in the view.
        codes: Vec<DetectedBarcode>,
    },
    /// The camera did not start, or stopped. It tries again when `active`
    /// turns true again, or the app comes back from the background.
    #[non_exhaustive]
    Error {
        /// [`DENIED`] (`"EACCES"`: the user does not let the app use the
        /// camera; only the system's settings change that), [`BUSY`]
        /// (`"EBUSY"`: another app has the camera), [`FAILED`] (`"EIO"`:
        /// the camera failed) or [`UNAVAILABLE`]
        /// (`"ERR_FEATURE_UNAVAILABLE_ON_PLATFORM"`: no camera to scan with
        /// here, or none facing the way `facing` asks), or [`UNDECLARED`]
        /// (`"ERR_PERMISSION_UNDECLARED"`: the app does not declare the
        /// camera's permission). Later releases may add codes.
        code: String,
        /// What went wrong, in words.
        message: String,
    },
}

/// Whether the platform has the scanner's native view.
pub(crate) fn scans_here() -> bool {
    matches!(os(), Os::Android | Os::Ios)
}

/// The camera's live view, filling the element as a photo app's
/// viewfinder does (cut at the sides the element is narrower in), with
/// the app's views (`children`) over it, reporting each code that comes
/// into view (`onScan`). It reads the whole view, or the part a
/// [`ScanArea`] among its children covers. It draws nothing over the
/// camera itself: the scan frame, its mask and the highlights are the
/// app's, placed in the view's points as codes are.
///
/// It reports a code once while it stays in view, and again once it was
/// out of view for a moment, the camera started again or a pause ended.
/// These are its limits for now, not promises: later releases may read
/// more.
///
/// - Each frame reads at most one linear code (EAN, UPC, Code 128 and the
///   like) and four 2D codes (QR, Aztec, Data Matrix, PDF417).
/// - A code of the same format and bytes in view twice is reported once.
/// - A code is new again after a second out of view.
/// - A linear code comes into view once two frames in a row read it, a
///   2D code at once: stripes that are no code now and then read as a
///   short linear one for a frame.
/// - Frames are analyzed at up to 1280 pixels on their longer side.
///
/// The camera runs while `active` and the app is in the foreground; the
/// system asks the user for it the first time. Where there is no camera to
/// scan with (the desktops, the web, the iOS simulator) the camera's place is
/// empty and the view reports `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` when
/// active; the children show all the same. Headless runs (`nsh test`)
/// scan with a fake camera the test shows codes to
/// (`"nsh-scanner/camera"`, the README's "Testing").
#[component]
pub fn ScannerView(props: ScannerViewProps, cx: Scope<ScannerViewEvent>) -> impl IntoElement {
    let surface = Surface::new();
    provide_context(surface);
    view()
        .overflow_hidden()
        .element_ref(&surface.view)
        .on_layout(move |frame: &Bounds<Points>| {
            surface.size.set((frame.size.width.0, frame.size.height.0));
            surface.place();
        })
        .child(camera(&props, cx, surface))
        .child(props.children)
}

/// The camera's layer of a [`ScannerView`], reading the part of `surface`
/// its area covers.
fn camera(props: &ScannerViewProps, cx: Scope<ScannerViewEvent>, surface: Surface) -> AnyElement {
    if let Some(fake) = fake::installed() {
        return fake::view_camera(fake, props, cx, surface.region, surface.size);
    }
    let region = surface.region;
    let ScannerViewProps {
        active,
        paused,
        formats,
        torch,
        zoom,
        facing,
        tap_to_focus,
        accessibility_label,
        ..
    } = *props;
    if !scans_here() {
        effect(move || {
            if active.get() {
                // After the element is in place, where its handler hears it.
                spawn(async move {
                    cx.emit(ScannerViewEvent::Error {
                        code: UNAVAILABLE.into(),
                        message: "there is no camera to scan with here".into(),
                    });
                });
            }
        });
        return view()
            .absolute()
            .inset_0()
            .optional_label(move || accessibility_label.get())
            .into_element();
    }
    native(VIEW_COMPONENT)
        .absolute()
        .inset_0()
        .prop("running", move || {
            JsonValue::Bool(active.get() && lifecycle() != Lifecycle::Background)
        })
        .prop("paused", move || JsonValue::Bool(paused.get()))
        .prop("formats", move || wire::formats_json(&formats.get()))
        .prop("scanArea", move || wire::region_json(region.get()))
        .prop("torch", move || JsonValue::Bool(torch.get()))
        .prop("zoom", move || wire::zoom_json(zoom.get()))
        .prop("facing", move || wire::facing_json(facing.get()))
        .prop("tapToFocus", move || JsonValue::Bool(tap_to_focus.get()))
        .accessible(true)
        .optional_label(move || accessibility_label.get())
        .on_native_event(move |event: &NativeEvent| match &*event.name {
            "scan" => {
                let codes = wire::codes_of(&event.data);
                if !codes.is_empty() {
                    cx.emit(ScannerViewEvent::Scan { codes });
                }
            }
            "paused" => cx.emit(ScannerViewEvent::Paused {
                codes: wire::codes_of(&event.data),
            }),
            "pausedLayout" => cx.emit(ScannerViewEvent::PausedLayout {
                codes: wire::codes_of(&event.data),
            }),
            "ready" => {
                let (torch, max_zoom) = wire::ready_of(&event.data);
                cx.emit(ScannerViewEvent::Ready { torch, max_zoom });
            }
            "error" => cx.emit(ScannerViewEvent::Error {
                code: wire::text(&event.data, "code"),
                message: wire::text(&event.data, "message"),
            }),
            _ => {}
        })
        .into_element()
}

/// The part of its [`ScannerView`] that is read: where it is laid out,
/// placed by its `class` among the view's children (or deeper), is where
/// codes are read; fewer pixels read faster. It draws nothing itself:
/// with `maskClass` it covers the view outside it, and its children are
/// what the app draws in it. One per view; outside a `ScannerView` it is
/// only a view.
///
/// It is measured whenever it or the scanner's view is laid out anew.
/// Its transforms do not move what is read, and the mask is drawn where
/// it is in the tree: over the views before it, under those after.
#[component]
pub fn ScanArea(props: ScanAreaProps) -> impl IntoElement {
    let surface = use_context::<Surface>();
    let area = element_ref();
    if let Some(surface) = surface {
        let number = surface.areas.with(|n| {
            *n += 1;
            *n
        });
        surface.area.replace(Some((number, area)));
        cleanup(move || {
            if surface.area.get().is_some_and(|(n, _)| n == number) {
                surface.area.replace(None);
                surface.region.set(Region::WHOLE);
            }
        });
    }
    let ScanAreaProps {
        mask_class,
        mask_style,
        children,
    } = props;
    // The mask reaches the view's longer side out from the area: to the
    // view's edges, whatever the area's place in it.
    let reach = move || {
        surface.map_or(0.0, |s| {
            let (width, height) = s.size.get();
            width.max(height)
        })
    };
    view()
        .element_ref(&area)
        .on_layout(move |_: &Bounds<Points>| {
            if let Some(surface) = surface {
                surface.place();
            }
        })
        // Mounted from the start, empty without a class: a mask mounting in
        // the pass the area's children mount in would land over them (NSH
        // inserts a branch on top when the branch after it mounts with it).
        .child(
            [Side::Top, Side::Bottom, Side::Left, Side::Right]
                .map(|side| mask(side, reach, mask_class, mask_style)),
        )
        .child(children)
}

/// A side of a [`ScanArea`].
#[derive(Clone, Copy)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

/// The mask beyond `side` of a [`ScanArea`], `reach` points out from it;
/// the top and bottom ones as wide as the view, the left and right ones
/// as high as the area, so the four do not overlap. Without a `class` it
/// takes no room.
fn mask(
    side: Side,
    reach: impl Fn() -> f32 + 'static,
    class: Prop<Option<SharedString>>,
    style: Prop<Style>,
) -> AnyElement {
    view()
        .absolute()
        .style_with(move |s| {
            let r = if class.get().is_some() { reach() } else { 0.0 };
            let (out, across) = (px(-r), px(r));
            match side {
                Side::Top => s.top(out).h(across).left(out).right(out),
                Side::Bottom => s.bottom(out).h(across).left(out).right(out),
                Side::Left => s.left(out).w(across).top(px(0.0)).bottom(px(0.0)),
                Side::Right => s.right(out).w(across).top(px(0.0)).bottom(px(0.0)),
            }
        })
        .pointer_events(PointerEvents::None)
        .accessibility_elements_hidden(true)
        .app_class(class)
        .inline_style(style)
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name `tests/headless.rs` finds the camera's native view by.
    #[test]
    fn the_native_view_keeps_its_name() {
        assert_eq!(VIEW_COMPONENT, "nsh-scanner/view");
    }
}
