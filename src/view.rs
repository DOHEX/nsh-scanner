use std::{
    collections::VecDeque,
    future::poll_fn,
    sync::{Arc, Mutex},
    task::{Poll, Waker},
};

use nsh_camera_kit::{
    Authorization, Camera, CameraDevice, CameraError, CameraFacing as KitFacing, CameraSession,
    CameraSessionConfig, CameraSessionEvent, CameraSessionState, CameraViewFit, CameraViewMirror,
    Lens, Resolution, TorchMode, ViewPoint, ViewfinderGeometry, camera_view,
};
use nsh_core::{
    Measurement, PressEvent,
    element::{ElementRef, Style, codes},
    platform::Lifecycle,
    prelude::*,
};

use crate::{
    decode::DetectedBarcode,
    facing::CameraFacing,
    fake,
    format::BarcodeFormat,
    geometry::Region,
    image::Rotation,
    pipeline::{Config, Pipeline, Report},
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
    /// likely paused for), else the newest frame. `onPaused` then
    /// tells the codes in it. The camera stays open, so it goes on at
    /// once; then every code in view is reported again, the ones the app
    /// paused for too.
    #[prop(default = false)]
    pub paused: Prop<bool>,
    /// The formats read (default `["qr_code"]`). Each one costs time on
    /// every frame. Only QR codes are built in by default: the linear
    /// formats need the crate's `linear` feature, Aztec, Data Matrix and
    /// PDF417 its `2d` feature; without it a format reads nothing.
    #[prop(default = vec![BarcodeFormat::QrCode])]
    pub formats: Prop<Vec<BarcodeFormat>>,
    /// Interpret `code_39` as Full ASCII (default false). When enabled,
    /// `+A` reads as `a` and invalid pairs reject only that code. Include
    /// `code_39` in `formats` and enable the `linear` feature to read it.
    #[prop(default = false)]
    pub code39_extended: Prop<bool>,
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
    /// Whether a tap on the camera focuses where it lands (default true).
    /// Taps on the app's views over the camera stay theirs; a paused view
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

#[derive(Clone, Copy)]
struct Surface {
    view: ElementRef,
    size: Signal<(f32, f32)>,
    area: Stored<Option<(u64, ElementRef)>>,
    areas: Stored<u64>,
    region: Signal<Region>,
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

    fn place(self) {
        let Some((_, area)) = self.area.get() else {
            return;
        };
        let asked = self.asked.with(|n| {
            *n += 1;
            *n
        });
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
    /// Once per pause, the codes read in the held frame, placed in the
    /// view. A linear code needs two different scan lines to agree on its
    /// format and bytes. A 2D code needs one read. The list is empty if
    /// no codes qualify or the view had no frame to hold.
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
        /// [`DENIED`] (`"EACCES"`), [`BUSY`] (`"EBUSY"`), [`FAILED`]
        /// (`"EIO"`), [`UNAVAILABLE`] (`"ERR_FEATURE_UNAVAILABLE_ON_PLATFORM"`),
        /// or [`UNDECLARED`] (`"ERR_PERMISSION_UNDECLARED"`).
        code: String,
        /// What went wrong, in words.
        message: String,
    },
}

#[derive(Default)]
struct ReportQueue {
    events: VecDeque<ScannerViewEvent>,
    closed: bool,
    waker: Option<Waker>,
}

impl ReportQueue {
    fn push(queue: &Mutex<Self>, event: ScannerViewEvent) {
        let waker = {
            let mut inner = queue.lock().unwrap_or_else(|e| e.into_inner());
            if inner.closed {
                return;
            }
            inner.events.push_back(event);
            inner.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn close(queue: &Mutex<Self>) {
        let waker = {
            let mut inner = queue.lock().unwrap_or_else(|e| e.into_inner());
            inner.closed = true;
            inner.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    async fn next(queue: &Mutex<Self>) -> Option<ScannerViewEvent> {
        poll_fn(|cx| {
            let mut inner = queue.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(event) = inner.events.pop_front() {
                return Poll::Ready(Some(event));
            }
            if inner.closed {
                return Poll::Ready(None);
            }
            inner.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

#[derive(Default)]
struct FrameContext {
    view_size: (f32, f32),
    mirrored: bool,
    geometry: Option<ViewfinderGeometry>,
}

#[derive(Clone, Copy)]
struct ReadyCapabilities {
    torch: bool,
    max_zoom: f32,
}

#[derive(Default)]
struct ScannerState {
    generation: u64,
    ready_pending: Option<ReadyCapabilities>,
    paused: bool,
    failed: bool,
    was_background: bool,
}

fn pick_device(devices: &[CameraDevice], facing: CameraFacing) -> Option<&CameraDevice> {
    let wanted = match facing {
        CameraFacing::Back => KitFacing::Back,
        CameraFacing::Front => KitFacing::Front,
    };
    let mut matching: Vec<&CameraDevice> = devices
        .iter()
        .filter(|device| device.facing == wanted)
        .collect();
    if matching.is_empty() && facing == CameraFacing::Back {
        matching = devices
            .iter()
            .filter(|device| matches!(device.facing, KitFacing::External | KitFacing::Unknown))
            .collect();
    }
    matching
        .iter()
        .copied()
        .find(|device| device.is_default && device.lens == Lens::MultiCam)
        .or_else(|| matching.iter().copied().find(|device| device.is_default))
        .or_else(|| matching.first().copied())
}

fn map_error(error: &CameraError) -> ScannerViewEvent {
    let code = match error.code() {
        nsh_camera_kit::EACCES => DENIED,
        nsh_camera_kit::EBUSY => BUSY,
        nsh_camera_kit::ERR_PERMISSION_UNDECLARED => UNDECLARED,
        nsh_camera_kit::ERR_FEATURE_UNAVAILABLE_ON_PLATFORM => UNAVAILABLE,
        _ => FAILED,
    };
    ScannerViewEvent::Error {
        code: code.to_owned(),
        message: error.message().to_owned(),
    }
}

/// The camera's live view, filling the element as a photo app's
/// viewfinder does (cut at the sides the element is narrower in), with
/// the app's views (`children`) over it, reporting each code that comes
/// into view (`onScan`). It reads the whole view, or the part a
/// [`ScanArea`] among its children covers. It draws nothing over the
/// camera itself: the scan frame, its mask and the highlights are the
/// app's, placed in the view's points as codes are.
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

fn camera(props: &ScannerViewProps, cx: Scope<ScannerViewEvent>, surface: Surface) -> AnyElement {
    if let Some(fake) = fake::installed() {
        return fake::view_camera(fake, props, cx, surface.region, surface.size);
    }
    kit_camera(props, cx, surface)
}

fn kit_camera(
    props: &ScannerViewProps,
    cx: Scope<ScannerViewEvent>,
    surface: Surface,
) -> AnyElement {
    let ScannerViewProps {
        active,
        paused,
        formats,
        code39_extended,
        torch,
        zoom,
        facing,
        tap_to_focus,
        accessibility_label,
        ..
    } = *props;

    let session = CameraSession::new(
        CameraSessionConfig::new()
            .with_target_resolution(Resolution::new(1280, 720))
            .with_pause_in_background(true),
    );
    let queue = Arc::new(Mutex::new(ReportQueue::default()));
    let frame_ctx = Arc::new(Mutex::new(FrameContext::default()));
    let state = stored(ScannerState::default());
    let retry = signal(0u64);

    let report_queue = queue.clone();
    let pipeline = match Pipeline::start(move |report| match report {
        Report::Scan(codes) => ReportQueue::push(&report_queue, ScannerViewEvent::Scan { codes }),
        Report::Held(codes) => ReportQueue::push(&report_queue, ScannerViewEvent::Paused { codes }),
        Report::HeldLayout(codes) => {
            ReportQueue::push(&report_queue, ScannerViewEvent::PausedLayout { codes })
        }
    }) {
        Ok(pipeline) => Arc::new(pipeline),
        Err(error) => {
            spawn(async move {
                cx.emit(ScannerViewEvent::Error {
                    code: FAILED.into(),
                    message: format!("the scanner's decoding thread did not start: {error}"),
                });
            });
            return view()
                .absolute()
                .inset_0()
                .optional_label(move || accessibility_label.get())
                .into_element();
        }
    };

    let feeder = pipeline.feeder();
    let frame_feeder = feeder.clone();
    let frame_ctx_cb = frame_ctx.clone();
    let frame_subscription = session.on_frame(move |frame| {
        let (view_size, mirrored) = {
            let guard = frame_ctx_cb.lock().unwrap_or_else(|e| e.into_inner());
            (guard.view_size, guard.mirrored)
        };
        frame_feeder.offer_camera_frame(frame, view_size, mirrored);
    });

    let event_sub = session.on_event(move |event| {
        if let CameraSessionEvent::Error(error) = event {
            state.with(|s| s.failed = true);
            cx.emit(ScannerViewEvent::Error {
                code: error.code,
                message: error.message,
            });
        }
    });

    effect(move || {
        let current = lifecycle();
        match current {
            Lifecycle::Background => {
                state.with(|s| s.was_background = true);
            }
            Lifecycle::Active => {
                let should_retry = state.with(|s| {
                    if s.was_background {
                        s.was_background = false;
                        s.failed
                    } else {
                        false
                    }
                });
                if should_retry {
                    retry.update(|n| *n = n.wrapping_add(1));
                }
            }
            Lifecycle::Inactive => {}
        }
    });

    let drain_queue = queue.clone();
    spawn(async move {
        while let Some(event) = ReportQueue::next(&drain_queue).await {
            cx.emit(event);
        }
    });

    {
        let session = session.clone();
        let queue = queue.clone();
        let pipeline = pipeline.clone();
        cleanup(move || {
            drop(frame_subscription);
            drop(event_sub);
            ReportQueue::close(&queue);
            drop(pipeline);
            spawn(async move {
                let _ = session.close().await;
            });
        });
    }

    {
        let frame_ctx = frame_ctx.clone();
        effect(move || {
            let size = surface.size.get();
            frame_ctx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .view_size = size;
        });
    }

    {
        let pipeline = pipeline.clone();
        effect(move || {
            pipeline.configure(Config {
                formats: formats.get(),
                code39_extended: code39_extended.get(),
                scan_area: surface.region.get(),
            });
        });
    }

    {
        let session = session.clone();
        let pipeline = pipeline.clone();
        let frame_ctx = frame_ctx.clone();
        effect(move || {
            let want_active = active.get();
            let want_facing = facing.get();
            let _ = retry.get();
            let generation = state.with(|s| {
                s.generation = s.generation.wrapping_add(1);
                s.generation
            });
            let session = session.clone();
            let pipeline = pipeline.clone();
            let frame_ctx = frame_ctx.clone();
            spawn(async move {
                if !want_active {
                    state.with(|s| s.failed = false);
                    pipeline.reset();
                    let _ = session.stop().await;
                    return;
                }
                if !Camera::available().await {
                    if state.with(|s| s.generation == generation) {
                        state.with(|s| s.failed = true);
                        cx.emit(ScannerViewEvent::Error {
                            code: UNAVAILABLE.into(),
                            message: "there is no camera to scan with here".into(),
                        });
                    }
                    return;
                }
                let mut auth = Camera::authorization().await;
                if auth == Authorization::NotDetermined {
                    auth = Camera::request_authorization().await;
                }
                if !state.with(|s| s.generation == generation) {
                    return;
                }
                match auth {
                    Authorization::Granted => {}
                    Authorization::Undeclared => {
                        state.with(|s| s.failed = true);
                        cx.emit(ScannerViewEvent::Error {
                            code: UNDECLARED.into(),
                            message: "the app does not declare the camera's permission".into(),
                        });
                        return;
                    }
                    Authorization::Unavailable => {
                        state.with(|s| s.failed = true);
                        cx.emit(ScannerViewEvent::Error {
                            code: UNAVAILABLE.into(),
                            message: "there is no camera to scan with here".into(),
                        });
                        return;
                    }
                    _ => {
                        state.with(|s| s.failed = true);
                        cx.emit(ScannerViewEvent::Error {
                            code: DENIED.into(),
                            message: "the user does not let the app use the camera".into(),
                        });
                        return;
                    }
                }
                let devices = Camera::devices().await;
                if !state.with(|s| s.generation == generation) {
                    return;
                }
                let Some(device) = pick_device(&devices, want_facing).cloned() else {
                    state.with(|s| s.failed = true);
                    let _ = session.stop().await;
                    cx.emit(ScannerViewEvent::Error {
                        code: UNAVAILABLE.into(),
                        message: format!("this device has no {} camera", want_facing.name()),
                    });
                    return;
                };
                frame_ctx.lock().unwrap_or_else(|e| e.into_inner()).mirrored =
                    CameraViewMirror::Auto.resolve(Some(device.facing));
                let config = CameraSessionConfig::new()
                    .with_device_id(device.id.clone())
                    .with_target_resolution(Resolution::new(1280, 720))
                    .with_pause_in_background(true);
                pipeline.reset();
                let outcome = match session.state() {
                    CameraSessionState::Idle => match session.configure(config).await {
                        Ok(()) => session.start().await,
                        Err(err) => Err(err),
                    },
                    CameraSessionState::Running | CameraSessionState::Paused => {
                        session.configure(config).await
                    }
                    CameraSessionState::Interrupted | CameraSessionState::Starting => {
                        let _ = session.stop().await;
                        match session.configure(config).await {
                            Ok(()) => session.start().await,
                            Err(err) => Err(err),
                        }
                    }
                    CameraSessionState::Closed => return,
                    _ => {
                        let _ = session.stop().await;
                        match session.configure(config).await {
                            Ok(()) => session.start().await,
                            Err(err) => Err(err),
                        }
                    }
                };
                if !state.with(|s| s.generation == generation) {
                    return;
                }
                if let Err(error) = outcome {
                    state.with(|s| s.failed = true);
                    cx.emit(map_error(&error));
                    return;
                }
                state.with(|s| s.failed = false);
                let want_paused = paused.get_untracked();
                if want_paused && session.state() == CameraSessionState::Running {
                    let _ = session.pause().await;
                }
                apply_controls(
                    &session,
                    &device,
                    torch.get_untracked(),
                    zoom.get_untracked(),
                )
                .await;
                if !state.with(|s| s.generation == generation) {
                    return;
                }
                let caps = ReadyCapabilities {
                    torch: device.has_torch,
                    max_zoom: device.max_zoom.max(1.0) as f32,
                };
                let emit_now = state.with(|s| {
                    if s.paused {
                        s.ready_pending = Some(caps);
                        false
                    } else {
                        s.ready_pending = None;
                        true
                    }
                });
                if emit_now {
                    cx.emit(ScannerViewEvent::Ready {
                        torch: caps.torch,
                        max_zoom: caps.max_zoom,
                    });
                }
            });
        });
    }

    {
        let session = session.clone();
        let pipeline = pipeline.clone();
        effect(move || {
            let want_paused = paused.get();
            let changed = state.with(|s| {
                if s.paused == want_paused {
                    false
                } else {
                    s.paused = want_paused;
                    true
                }
            });
            if !changed {
                return;
            }
            pipeline.pause(want_paused);
            let session = session.clone();
            spawn(async move {
                if want_paused {
                    if session.state() == CameraSessionState::Running {
                        let _ = session.pause().await;
                    }
                } else {
                    if session.state() == CameraSessionState::Paused {
                        let _ = session.resume().await;
                    }
                    let pending = state.with(|s| s.ready_pending.take());
                    if let Some(caps) = pending {
                        cx.emit(ScannerViewEvent::Ready {
                            torch: caps.torch,
                            max_zoom: caps.max_zoom,
                        });
                    }
                }
            });
        });
    }

    {
        let session = session.clone();
        effect(move || {
            let want_torch = torch.get();
            let want_zoom = zoom.get();
            let session = session.clone();
            spawn(async move {
                if let Some(device) = session.device() {
                    apply_controls(&session, &device, want_torch, want_zoom).await;
                }
            });
        });
    }

    let tap_session = session.clone();
    let tap_ctx = frame_ctx.clone();
    let geo_ctx = frame_ctx;
    let geo_feeder = feeder;

    camera_view()
        .absolute()
        .inset_0()
        .session(session)
        .fit(CameraViewFit::Cover)
        .mirrored(CameraViewMirror::Auto)
        .accessibility_label(move || accessibility_label.get())
        .on_geometry_change(move |geometry: &ViewfinderGeometry| {
            {
                let mut guard = geo_ctx.lock().unwrap_or_else(|e| e.into_inner());
                guard.geometry = Some(*geometry);
                guard.view_size = (geometry.view_width as f32, geometry.view_height as f32);
                guard.mirrored = geometry.mirrored;
            }
            geo_feeder.view_changed(
                Rotation::from_kit(geometry.rotation),
                (geometry.view_width as f32, geometry.view_height as f32),
            );
        })
        .child(
            view()
                .absolute()
                .inset_0()
                .on_press(move |event: &PressEvent| {
                    if !tap_to_focus.get_untracked() || paused.get_untracked() {
                        return;
                    }
                    let geometry = tap_ctx.lock().unwrap_or_else(|e| e.into_inner()).geometry;
                    let Some(geometry) = geometry else {
                        return;
                    };
                    let point = ViewPoint::new(
                        f64::from(event.position.x.0),
                        f64::from(event.position.y.0),
                    );
                    let Some(normalized) = geometry.view_to_normalized_clamped(point) else {
                        return;
                    };
                    let session = tap_session.clone();
                    spawn(async move {
                        if let Some(device) = session.device() {
                            if device.supports_focus_point {
                                let _ = session.focus_at(normalized.x, normalized.y).await;
                            }
                            if device.supports_exposure_point {
                                let _ = session.expose_at(normalized.x, normalized.y).await;
                            }
                        }
                    });
                }),
        )
        .into_element()
}

async fn apply_controls(
    session: &CameraSession,
    device: &CameraDevice,
    want_torch: bool,
    want_zoom: f32,
) {
    if !matches!(
        session.state(),
        CameraSessionState::Running | CameraSessionState::Paused
    ) {
        return;
    }
    let zoom = if want_zoom.is_finite() {
        f64::from(want_zoom).max(1.0)
    } else {
        1.0
    };
    let _ = session.set_zoom(zoom).await;
    if device.has_torch {
        let mode = if want_torch {
            TorchMode::On
        } else {
            TorchMode::Off
        };
        let _ = session.set_torch(mode).await;
    }
}

/// The part of its [`ScannerView`] that is read: where it is laid out,
/// placed by its `class` among the view's children (or deeper), is where
/// codes are read; fewer pixels read faster. It draws nothing itself:
/// with `maskClass` it covers the view outside it, and its children are
/// what the app draws in it. One per view; outside a `ScannerView` it is
/// only a view.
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
        .child(
            [Side::Top, Side::Bottom, Side::Left, Side::Right]
                .map(|side| mask(side, reach, mask_class, mask_style)),
        )
        .child(children)
}

#[derive(Clone, Copy)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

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
