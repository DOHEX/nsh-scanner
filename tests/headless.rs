use std::time::Duration;

use nsh_camera_kit::{
    Authorization, CameraDevice, CameraError, CameraErrorKind, CameraFacing as KitFacing,
    CameraFormat, FakeCamera, InterruptionReason, Lens,
};
#[cfg(feature = "qr")]
use nsh_camera_kit::{Frame as CameraFrame, PixelFormat, Plane, Rotation as KitRot, TorchMode};
use nsh_core::{
    MountBatch, MountItem,
    element::{Root, declarations},
    platform::{Lifecycle, Os},
    prelude::*,
};
use nsh_engine::{Engine, EngineConfig, Environment, MountSink};
use nsh_scanner::{
    BarcodeFormat, CameraAccess, CameraFacing, Scanner, ScannerViewEvent, scan_area, scanner_view,
};
use nsh_testing::Headless;

#[cfg(feature = "qr")]
const QR_URL: &str =
    "https://github.com/DOHEX/nsh-scanner/blob/main/README.md#scannerview-points-order";
const PORTRAIT: (f32, f32) = (400.0, 800.0);

fn size((width, height): (f32, f32)) -> Size<Points> {
    Size::new(px(width), px(height))
}

#[cfg(feature = "qr")]
fn fixture(name: &str) -> image::GrayImage {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    image::open(dir.join(name)).unwrap().to_luma8()
}

#[cfg(feature = "qr")]
fn qr_fixture() -> image::GrayImage {
    fixture("generated/qr_code.png")
}

#[cfg(feature = "qr")]
fn qr_luma_frame(width: u32, height: u32, offset_x: u32, offset_y: u32) -> Vec<u8> {
    let qr = qr_fixture();
    let mut canvas = vec![255u8; (width * height) as usize];
    for y in 0..qr.height() {
        for x in 0..qr.width() {
            let dx = offset_x + x;
            let dy = offset_y + y;
            if dx < width && dy < height {
                canvas[(dy * width + dx) as usize] = qr.get_pixel(x, y)[0];
            }
        }
    }
    canvas
}

#[cfg(feature = "qr")]
fn yuv420_chroma(width: u32, height: u32) -> (Vec<u8>, Vec<u8>) {
    let chroma_w = width.div_ceil(2) as usize;
    let chroma_h = height.div_ceil(2) as usize;
    (
        vec![128u8; chroma_w * chroma_h],
        vec![128u8; chroma_w * chroma_h],
    )
}

#[cfg(feature = "qr")]
fn push_frame(
    fake: &FakeCamera,
    device_id: &str,
    y: &[u8],
    width: u32,
    height: u32,
    rotation: KitRot,
) -> usize {
    let (u, v) = yuv420_chroma(width, height);
    let cw = width.div_ceil(2) as usize;
    let frame = CameraFrame::new(
        width,
        height,
        PixelFormat::Yuv420 {
            y: Plane::new(y, width as usize, 1),
            u: Plane::new(&u, cw, 1),
            v: Plane::new(&v, cw, 1),
        },
    )
    .unwrap()
    .with_rotation(rotation);
    fake.push_frame(device_id, &frame)
}

fn fake_with_square_formats() -> FakeCamera {
    let fake = FakeCamera::new();
    fake.set_authorization(Authorization::Granted);
    fake.set_devices(vec![
        CameraDevice::new("fake-back", "Fake Back", KitFacing::Back, Lens::MultiCam)
            .with_default(true)
            .with_torch(true)
            .with_zoom_range(1.0, 8.0)
            .with_focus_point(true)
            .with_exposure_point(true)
            .with_formats(vec![CameraFormat::new(640, 640, 15.0, 30.0)]),
        CameraDevice::new("fake-front", "Fake Front", KitFacing::Front, Lens::Wide)
            .with_zoom_range(1.0, 4.0)
            .with_focus_point(false)
            .with_formats(vec![CameraFormat::new(640, 640, 15.0, 30.0)]),
    ]);
    fake
}

fn button(label: &'static str, press: impl Fn() + 'static) -> impl IntoElement {
    view().on_press(press).child(text(label))
}

#[component]
fn ScanHarness() -> impl IntoElement {
    let active = signal(true);
    let paused = signal(false);
    let torch = signal(false);
    let zoom = signal(1.0f32);
    let facing = signal(CameraFacing::Back);
    let framed = signal(true);
    let events = signal(String::from("events"));
    let note = move |name: &str| {
        events.update(|log| {
            log.push(' ');
            log.push_str(name);
        })
    };
    let ready_info = signal(String::from("pending"));
    let last_scan = signal(String::from("none"));
    let last_paused = signal(String::from("none"));
    let last_moved = signal(String::from("none"));
    let last_error = signal(String::from("none"));

    view()
        .size_full()
        .child(
            scanner_view()
                .flex_1()
                .items_center()
                .justify_center()
                .active(move || active.get())
                .paused(move || paused.get())
                .torch(move || torch.get())
                .zoom(move || zoom.get())
                .facing(move || facing.get())
                .formats(vec![BarcodeFormat::QrCode])
                .child(when(
                    move || framed.get(),
                    || scan_area().w(px(300.0)).h(px(300.0)).mask_class("bg-black"),
                ))
                .on_ready(move |event: &ScannerViewEvent| {
                    note("ready");
                    if let ScannerViewEvent::Ready {
                        torch: has_torch,
                        max_zoom,
                        ..
                    } = event
                    {
                        ready_info.set(format!("ready:{has_torch}:{max_zoom}"));
                    }
                })
                .on_scan(move |event: &ScannerViewEvent| {
                    note("scan");
                    if let ScannerViewEvent::Scan { codes, .. } = event
                        && let Some(code) = codes.first()
                    {
                        let cx = code.bounding_box.x + code.bounding_box.width * 0.5;
                        let cy = code.bounding_box.y + code.bounding_box.height * 0.5;
                        last_scan.set(format!("scan:{}@{:.0},{:.0}", code.raw_value, cx, cy));
                    }
                })
                .on_paused(move |event: &ScannerViewEvent| {
                    note("paused");
                    if let ScannerViewEvent::Paused { codes, .. } = event {
                        last_paused.set(format!("paused:{}", codes.len()));
                    }
                })
                .on_paused_layout(move |event: &ScannerViewEvent| {
                    note("paused_layout");
                    if let ScannerViewEvent::PausedLayout { codes, .. } = event
                        && let Some(code) = codes.first()
                    {
                        let cx = code.bounding_box.x + code.bounding_box.width * 0.5;
                        let cy = code.bounding_box.y + code.bounding_box.height * 0.5;
                        last_moved.set(format!("moved:{:.0},{:.0}", cx, cy));
                    }
                })
                .on_error(move |event: &ScannerViewEvent| {
                    note("error");
                    if let ScannerViewEvent::Error { code, .. } = event {
                        last_error.set(format!("error:{code}"));
                    }
                }),
        )
        .child(
            view()
                .absolute()
                .top(px(0.0))
                .flex_row()
                .child(button("Pause", move || paused.set(true)))
                .child(button("Resume", move || paused.set(false)))
                .child(button("Stop", move || active.set(false)))
                .child(button("Start", move || active.set(true)))
                .child(button("TorchOn", move || torch.set(true)))
                .child(button("Zoom3", move || zoom.set(3.0)))
                .child(button("Front", move || facing.set(CameraFacing::Front)))
                .child(button("Back", move || facing.set(CameraFacing::Back)))
                .child(button("Whole", move || framed.set(false))),
        )
        .child(
            view()
                .absolute()
                .bottom(px(0.0))
                .child(text(move || if paused.get() { "holding" } else { "live" }))
                .child(text(move || events.get()))
                .child(text(move || ready_info.get()))
                .child(text(move || last_scan.get()))
                .child(text(move || last_paused.get()))
                .child(text(move || last_moved.get()))
                .child(text(move || last_error.get())),
        )
}

fn harness(fake: &FakeCamera) -> Headless {
    Headless::start(EngineConfig {
        viewport: size((400.0, 400.0)),
        context: fake.engine_context(),
        ..EngineConfig::new(Root::of::<ScanHarness>())
    })
    .unwrap()
}

fn wait_for_capture(app: &mut Headless, fake: &FakeCamera, paused: bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let captures = fake.active_captures();
        if matches!(&captures[..], [capture] if capture.paused == paused) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected paused={paused}, got {captures:?}"
        );
        app.wait(Duration::from_millis(10)).unwrap();
    }
}

fn background(app: &mut Headless) {
    app.set_environment("background", |env| env.lifecycle = Lifecycle::Background)
        .unwrap();
}

fn foreground(app: &mut Headless) {
    app.set_environment("active", |env| env.lifecycle = Lifecycle::Active)
        .unwrap();
}

#[test]
fn clearing_pause_in_background_resumes_capture_on_return() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    app.press("Pause").unwrap();
    app.wait_for("text:events ready paused").unwrap();
    wait_for_capture(&mut app, &fake, true);
    background(&mut app);
    assert!(fake.active_captures().is_empty());
    app.press("Resume").unwrap();
    app.wait_for("text:live").unwrap();
    foreground(&mut app);
    app.wait_for("text:events ready paused ready").unwrap();
    wait_for_capture(&mut app, &fake, false);
}

#[test]
fn a_pause_that_finishes_after_resume_does_not_leave_the_camera_paused() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    fake.set_defer_pause_changes(true);
    app.press("Pause").unwrap();
    app.wait_for("text:events ready paused").unwrap();
    assert_eq!(fake.pending_pause_change_count(), 1);
    app.press("Resume").unwrap();
    app.wait_for("text:live").unwrap();
    fake.set_defer_pause_changes(false);
    assert!(fake.complete_next_pause_change(Ok(())));
    wait_for_capture(&mut app, &fake, false);
    assert_eq!(app.screen().matches("text:events ready paused"), Ok(true));
}

#[test]
fn clearing_pause_during_a_system_interruption_resumes_the_camera() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    app.press("Pause").unwrap();
    app.wait_for("text:events ready paused").unwrap();
    fake.inject_interruption(InterruptionReason::System);
    app.press("Resume").unwrap();
    app.wait_for("text:live").unwrap();
    fake.end_interruption(InterruptionReason::System);
    wait_for_capture(&mut app, &fake, false);
    assert_eq!(app.screen().matches("text:events ready paused"), Ok(true));
}

#[test]
fn a_background_restart_while_paused_reports_ready_only_on_resume() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    app.press("Pause").unwrap();
    app.wait_for("text:events ready paused").unwrap();
    background(&mut app);
    foreground(&mut app);
    wait_for_capture(&mut app, &fake, true);
    assert_eq!(app.screen().matches("text:events ready paused"), Ok(true));
    app.press("Resume").unwrap();
    app.wait_for("text:events ready paused ready").unwrap();
    wait_for_capture(&mut app, &fake, false);
}

#[cfg(feature = "qr")]
fn scan_qr(app: &mut Headless, fake: &FakeCamera) {
    let pixels = qr_luma_frame(640, 640, 200, 200);
    assert_eq!(
        push_frame(fake, "fake-back", &pixels, 640, 640, KitRot::Upright),
        1
    );
    app.wait_for("text:events ready scan").unwrap();
}

#[cfg(feature = "qr")]
#[test]
fn identical_qr_codes_are_reported_once_when_paused() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    app.press("Whole").unwrap();
    let mut frame = image::GrayImage::from_pixel(640, 640, image::Luma([255]));
    let qr = qr_fixture();
    image::imageops::replace(&mut frame, &qr, 5, 5);
    image::imageops::replace(&mut frame, &qr, 360, 360);
    assert_eq!(
        push_frame(&fake, "fake-back", &frame, 640, 640, KitRot::Upright),
        1
    );
    app.wait_for("text:events ready scan").unwrap();
    app.press("Pause").unwrap();
    app.wait_for("text:events ready scan paused").unwrap();
    assert_eq!(app.screen().matches("text:paused:1"), Ok(true));
}

#[cfg(feature = "qr")]
#[test]
fn a_new_camera_cannot_hold_the_previous_cameras_frame() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    scan_qr(&mut app, &fake);
    app.press("Front").unwrap();
    app.wait_for("text:ready:false:4").unwrap();
    let blank = vec![255; 640 * 640];
    assert_eq!(
        push_frame(&fake, "fake-front", &blank, 640, 640, KitRot::Upright),
        1
    );
    app.press("Pause").unwrap();
    app.wait_for("text:events ready scan ready paused").unwrap();
    assert_eq!(app.screen().matches("text:paused:0"), Ok(true));
}

#[cfg(feature = "qr")]
#[test]
fn stopping_then_pausing_keeps_the_last_frame_until_resume() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    scan_qr(&mut app, &fake);
    app.press("Stop").unwrap();
    app.press("Pause").unwrap();
    app.wait_for("text:paused:1").unwrap();
    app.press("Start").unwrap();
    wait_for_capture(&mut app, &fake, true);
    assert_eq!(
        app.screen().matches("text:events ready scan paused"),
        Ok(true)
    );
    app.press("Resume").unwrap();
    app.wait_for("text:events ready scan paused ready").unwrap();
}

#[cfg(feature = "qr")]
#[test]
fn returning_from_background_reports_ready_and_the_same_code_again() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:events ready").unwrap();
    scan_qr(&mut app, &fake);
    background(&mut app);
    assert!(fake.active_captures().is_empty());
    foreground(&mut app);
    app.wait_for("text:events ready scan ready").unwrap();
    assert_eq!(fake.capture_start_count(), 2);
    let pixels = qr_luma_frame(640, 640, 200, 200);
    assert_eq!(
        push_frame(&fake, "fake-back", &pixels, 640, 640, KitRot::Upright),
        1
    );
    app.wait_for("text:events ready scan ready scan").unwrap();
}

#[test]
fn a_start_failure_is_reported_once_and_a_later_failure_is_still_reported() {
    let fake = fake_with_square_formats();
    fake.set_start_error(Some(CameraError::new(CameraErrorKind::Busy, "in use")));
    let mut app = harness(&fake);
    app.wait_for("text:error:EBUSY").unwrap();
    fake.set_start_error(None);
    app.press("Stop").unwrap();
    app.press("Start").unwrap();
    app.wait_for("text:ready:true:8").unwrap();
    assert_eq!(app.screen().matches("text:events error ready"), Ok(true));
    fake.inject_session_error(
        "fake-back",
        CameraError::new(CameraErrorKind::Busy, "in use"),
    );
    app.wait_for("text:events error ready error").unwrap();
}

#[cfg(feature = "qr")]
#[test]
fn scanner_view_decodes_zero_copy_frames_projects_scan_area_and_handles_pause_and_controls() {
    let fake = fake_with_square_formats();
    let mut app = harness(&fake);
    app.wait_for("text:ready:true:8").unwrap();

    let outside_qr = qr_luma_frame(640, 640, 0, 0);
    assert_eq!(
        push_frame(&fake, "fake-back", &outside_qr, 640, 640, KitRot::Upright),
        1
    );
    app.wait(Duration::from_millis(120)).unwrap();
    assert_eq!(app.screen().matches("text:events ready"), Ok(true));

    let centered_qr = qr_luma_frame(640, 640, 200, 200);
    assert_eq!(
        push_frame(&fake, "fake-back", &centered_qr, 640, 640, KitRot::Upright),
        1
    );
    app.wait_for(&format!("text:scan:{QR_URL}@210,210"))
        .unwrap();

    app.press("TorchOn").unwrap();
    app.press("Zoom3").unwrap();
    app.wait(Duration::from_millis(50)).unwrap();
    let captures = fake.active_captures();
    assert_eq!(captures.len(), 1);
    assert_eq!(captures[0].torch, TorchMode::On);
    assert!((captures[0].zoom - 3.0).abs() < 1e-6);

    app.press("Pause").unwrap();
    app.wait_for("text:paused:1").unwrap();
    assert_eq!(
        push_frame(&fake, "fake-back", &centered_qr, 640, 640, KitRot::Upright),
        0
    );

    app.set_viewport(Size::new(px(200.0), px(400.0))).unwrap();
    app.wait_for("text:moved:110,210").unwrap();

    app.set_viewport(Size::new(px(400.0), px(400.0))).unwrap();
    app.press("Resume").unwrap();
    wait_for_capture(&mut app, &fake, false);
    app.press("Front").unwrap();
    app.wait_for("text:ready:false:4").unwrap();
    assert_eq!(fake.active_captures()[0].device_id, "fake-front");
    let off_center = qr_luma_frame(640, 640, 120, 200);
    assert_eq!(
        push_frame(&fake, "fake-front", &off_center, 640, 640, KitRot::Upright),
        1
    );
    app.wait_for(&format!("text:scan:{QR_URL}@240,210"))
        .unwrap();
}

#[test]
fn scanner_view_surfaces_auth_busy_missing_camera_and_background_lifecycle() {
    let fake = fake_with_square_formats();
    fake.set_authorization(Authorization::Denied);
    {
        let _guard = fake.enter();
        assert_eq!(Scanner::access(), CameraAccess::Denied);
    }
    let mut denied_app = harness(&fake);
    denied_app.wait_for("text:error:EACCES").unwrap();
    fake.set_authorization(Authorization::Granted);
    background(&mut denied_app);
    foreground(&mut denied_app);
    denied_app.wait_for("text:ready:true:8").unwrap();
    drop(denied_app);

    let fake2 = fake_with_square_formats();
    fake2.set_devices(vec![
        CameraDevice::new("fake-back", "Back Only", KitFacing::Back, Lens::Wide)
            .with_default(true)
            .with_formats(vec![CameraFormat::new(640, 640, 15.0, 30.0)]),
    ]);
    let mut app = harness(&fake2);
    app.wait_for("text:ready:false:1").unwrap();

    app.press("Front").unwrap();
    app.wait_for("text:error:ERR_FEATURE_UNAVAILABLE_ON_PLATFORM")
        .unwrap();

    app.press("Back").unwrap();
    app.wait_for("text:events ready error ready").unwrap();
    background(&mut app);
    assert!(fake2.active_captures().is_empty());
    foreground(&mut app);
    app.wait_for("text:events ready error ready ready").unwrap();
    assert_eq!(fake2.active_captures().len(), 1);

    fake2.inject_session_error(
        "fake-back",
        CameraError::new(CameraErrorKind::Busy, "camera held by another app"),
    );
    app.wait_for("text:error:EBUSY").unwrap();
    background(&mut app);
    foreground(&mut app);
    app.wait_for("text:events ready error ready ready error ready")
        .unwrap();
    assert_eq!(fake2.active_captures().len(), 1);
}

#[component]
fn WindowedScanHarness() -> impl IntoElement {
    nsh_core::element::desktop::window()
        .id("main")
        .content(scan_harness)
}

#[test]
fn without_a_camera_the_view_reports_it_unavailable() {
    for os in [Os::Web, Os::Windows] {
        let mut app = Headless::start(EngineConfig {
            environment: Environment {
                os,
                lifecycle: Lifecycle::Active,
                ..Environment::default()
            },
            viewport: size(PORTRAIT),
            ..EngineConfig::new(Root::of::<WindowedScanHarness>())
        })
        .unwrap();
        app.wait_for("text:error:ERR_FEATURE_UNAVAILABLE_ON_PLATFORM")
            .unwrap();
    }
}

struct ChannelSink(std::sync::mpsc::Sender<MountBatch>);

impl MountSink for ChannelSink {
    fn submit(&self, batch: MountBatch) {
        let _ = self.0.send(batch);
    }
}

#[component]
fn MaskLayoutScreen() -> impl IntoElement {
    view().size_full().child(
        scanner_view()
            .flex_1()
            .items_center()
            .justify_center()
            .active(false)
            .child(
                view()
                    .w(px(320.0))
                    .h(px(400.0))
                    .child(scan_area().w(px(320.0)).h(px(320.0)).mask_class("bg-black")),
            ),
    )
}

#[test]
fn the_mask_covers_the_view_around_the_area() {
    let (tx, rx) = std::sync::mpsc::channel();
    let config = EngineConfig {
        environment: Environment {
            os: Os::Android,
            lifecycle: Lifecycle::Active,
            ..Environment::default()
        },
        viewport: size(PORTRAIT),
        ..EngineConfig::new(Root::of::<MaskLayoutScreen>())
    };
    let _engine = Engine::start(config, || nsh_core::ApproxTextEngine, ChannelSink(tx)).unwrap();
    let mut laid = Vec::new();
    while let Ok(batch) = rx.recv_timeout(Duration::from_millis(300)) {
        for item in batch.items {
            if let MountItem::Frame { frame, .. } = item {
                laid.push([
                    frame.origin.x.0,
                    frame.origin.y.0,
                    frame.size.width.0,
                    frame.size.height.0,
                ]);
            }
        }
    }
    let reach = PORTRAIT.1;
    for wanted in [
        [-reach, -reach, 320.0 + 2.0 * reach, reach],
        [-reach, 320.0, 320.0 + 2.0 * reach, reach],
        [-reach, 0.0, reach, 320.0],
        [320.0, 0.0, reach, 320.0],
    ] {
        assert!(laid.contains(&wanted), "no {wanted:?} in {laid:?}");
    }
}

#[test]
fn tsx_gets_the_scanner_with_its_props_and_types() {
    let registry = nsh_scanner::__nsh_native_module();
    let declared = declarations(&registry, &[]);
    for wanted in [
        "export declare const ScannerView: ((props: ScannerViewProps) => JSX.Element);",
        "  active?: boolean;",
        "  formats?: (BarcodeFormat)[];",
        "  code39Extended?: boolean;",
        "  accessibilityLabel?: string | null;",
        "  children?: JSX.Element;",
        "export declare const ScanArea: ((props: ScanAreaProps) => JSX.Element);",
        "  maskClass?: string | null;",
        "  onScan?: (event: { codes: (DetectedBarcode)[] }) => void;",
        "  paused?: boolean;",
        "  onPaused?: (event: { codes: (DetectedBarcode)[] }) => void;",
        "  onPausedLayout?: (event: { codes: (DetectedBarcode)[] }) => void;",
        "  onReady?: (event: { torch: boolean; maxZoom: number }) => void;",
        "  torch?: boolean;",
        "  zoom?: number;",
        "  facing?: CameraFacing;",
        "  tapToFocus?: boolean;",
        "export type CameraFacing = \"back\" | \"front\";",
        "  onError?: (event: { code: string; message: string }) => void;",
        "export type BarcodeFormat = \"aztec\" | \"code_128\" | \"code_39\" | \"code_93\" | \"codabar\" | \"data_matrix\" | \"ean_13\" | \"ean_8\" | \"itf\" | \"pdf417\" | \"qr_code\" | \"upc_a\" | \"upc_e\";",
        "export interface DetectedBarcode {",
        "  rawValue: string;",
        "  bytes: Uint8Array;",
        "  gs1: boolean;",
        "  sequence?: Sequence | null;",
        "  boundingBox: Rect;",
        "  points: (Point)[];",
        "export interface Sequence {",
        "  index: number;",
        "  total: number;",
        "  parity: number;",
        "export type CameraAccess = \"granted\" | \"notDetermined\" | \"denied\" | \"unavailable\" | \"undeclared\";",
        "export declare const Scanner: ScannerModule;",
        "  available(): Promise<boolean>;",
        "  access(): CameraAccess;",
        "  requestAccess(): Promise<CameraAccess>;",
    ] {
        assert!(declared.contains(wanted), "no {wanted} in\n{declared}");
    }
    assert!(!declared.contains("scanArea?:"), "{declared}");
}

#[cfg(all(feature = "linear", feature = "qr"))]
mod paused {
    use super::*;

    #[component]
    fn LinearAndQr() -> impl IntoElement {
        let paused = signal(false);
        let result = signal(String::new());
        view()
            .size_full()
            .child(
                scanner_view()
                    .size_full()
                    .formats(vec![
                        BarcodeFormat::QrCode,
                        BarcodeFormat::Ean8,
                        BarcodeFormat::UpcA,
                        BarcodeFormat::Code39,
                    ])
                    .code39_extended(true)
                    .paused(move || paused.get())
                    .on_ready(move |_: &ScannerViewEvent| result.set("ready".to_owned()))
                    .on_scan(move |event: &ScannerViewEvent| {
                        if let ScannerViewEvent::Scan { codes, .. } = event {
                            result.set(format!("scan:{}", codes[0].raw_value));
                        }
                    })
                    .on_paused(move |event: &ScannerViewEvent| {
                        if let ScannerViewEvent::Paused { codes, .. } = event {
                            let values: Vec<_> =
                                codes.iter().map(|code| code.raw_value.as_str()).collect();
                            result.set(format!("held:{}", values.join(",")));
                        }
                    }),
            )
            .child(
                view()
                    .absolute()
                    .child(button("Pause", move || paused.set(true)))
                    .child(text(move || result.get())),
            )
    }

    fn scan_with_qr(mut frame: image::GrayImage) -> (Headless, FakeCamera, image::GrayImage) {
        let qr =
            image::imageops::resize(&qr_fixture(), 90, 90, image::imageops::FilterType::Nearest);
        image::imageops::replace(&mut frame, &qr, 0, 0);
        let (w, h) = frame.dimensions();
        let fake = fake_with_square_formats();
        let mut app = Headless::start(EngineConfig {
            viewport: size((w as f32, h as f32)),
            context: fake.engine_context(),
            ..EngineConfig::new(Root::of::<LinearAndQr>())
        })
        .unwrap();
        app.wait_for("text:ready").unwrap();
        assert_eq!(
            push_frame(&fake, "fake-back", &frame, w, h, KitRot::Upright),
            1
        );
        app.wait_for(&format!("text:scan:{QR_URL}")).unwrap();
        (app, fake, frame)
    }

    fn check_held(frame: image::GrayImage, expected: &[&str]) {
        let (mut app, _fake, _) = scan_with_qr(frame);
        app.press("Pause").unwrap();
        app.wait_for(&format!("text:held:{}", expected.join(",")))
            .unwrap();
    }

    #[test]
    fn code_39_extended_reads_the_same_text_live_and_paused() {
        let (mut app, fake, frame) = scan_with_qr(fixture("zxing/code39-2/2.png"));
        let (w, h) = frame.dimensions();
        assert_eq!(
            push_frame(&fake, "fake-back", &frame, w, h, KitRot::Upright),
            1
        );
        app.wait_for("text:scan:12ab").unwrap();
        app.press("Pause").unwrap();
        app.wait_for(&format!("text:held:12ab,{QR_URL}")).unwrap();
    }

    #[test]
    fn a_pause_keeps_the_qr_code_without_reporting_stripes_as_an_ean() {
        check_held(fixture("zxing/falsepositives-2/10.png"), &[QR_URL]);
    }

    #[test]
    fn a_pause_recovers_the_upc_when_the_first_line_misreads_it() {
        let horizontal = fixture("zxing/upca-1/4.png");
        let vertical = image::imageops::rotate90(&horizontal);
        for frame in [horizontal, vertical] {
            check_held(frame, &["070097025088", QR_URL]);
        }
    }
}
