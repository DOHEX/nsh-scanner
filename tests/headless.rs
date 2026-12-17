//! The scanner's view headless, in an engine with a Rust root: what its
//! element sends the camera's native view, the camera's codes and errors
//! coming back as the view's events, and what the view is where there is
//! no camera.

use std::{
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

use nsh_core::{
    ApproxTextEngine, EventKind, EventPayload, MountBatch, MountItem,
    element::{Root, declarations},
    platform::{Lifecycle, Os, is_reserved_component},
    prelude::*,
};
use nsh_engine::{Engine, EngineConfig, Environment, MountSink};
use nsh_scanner::{BarcodeFormat, CameraFacing, ScannerViewEvent, scan_area, scanner_view};
use serde_json::{Value, json};

struct ChannelSink(Sender<MountBatch>);

impl MountSink for ChannelSink {
    fn submit(&self, batch: MountBatch) {
        let _ = self.0.send(batch);
    }
}

fn environment(os: Os, lifecycle: Lifecycle) -> Environment {
    Environment {
        os,
        lifecycle,
        ..Environment::default()
    }
}

/// A phone's screen held upright, in points; turned, the two swap.
const PORTRAIT: (f32, f32) = (400.0, 800.0);

fn size((width, height): (f32, f32)) -> Size<Points> {
    Size::new(px(width), px(height))
}

/// Runs `root` on a phone of `os` held upright, in the foreground.
fn start(root: Root, os: Os) -> (Engine, Receiver<MountBatch>) {
    let (tx, rx) = channel();
    let config = EngineConfig {
        environment: environment(os, Lifecycle::Active),
        viewport: size(PORTRAIT),
        ..EngineConfig::new(root)
    };
    let engine = Engine::start(config, || ApproxTextEngine, ChannelSink(tx)).unwrap();
    (engine, rx)
}

/// The batches until `done` holds for one (or nothing came for 500ms).
fn until(rx: &Receiver<MountBatch>, mut done: impl FnMut(&MountBatch) -> bool) -> Vec<MountBatch> {
    let mut batches = Vec::new();
    while let Ok(batch) = rx.recv_timeout(Duration::from_millis(500)) {
        let stop = done(&batch);
        batches.push(batch);
        if stop {
            break;
        }
    }
    batches
}

/// Whether `batch` shows the text `wanted`.
fn shows(batch: &MountBatch, wanted: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item, MountItem::Text { text, .. } if text.text == wanted))
}

/// The ids of the scanner's native views mounted in `batches`.
/// The native component of `ScannerView` on Android, as the crate names
/// it; not a part of its API.
const VIEW_COMPONENT: &str = "nsh-scanner/view";

fn cameras(batches: &[MountBatch]) -> Vec<u32> {
    batches
        .iter()
        .flat_map(|batch| &batch.items)
        .filter_map(|item| match item {
            MountItem::Component { id, name } if &**name == VIEW_COMPONENT => Some(*id),
            _ => None,
        })
        .collect()
}

/// The value the prop `key` of element `id` last took in `batches`.
fn prop(batches: &[MountBatch], id: u32, key: &str) -> Option<Value> {
    batches
        .iter()
        .flat_map(|batch| &batch.items)
        .filter_map(|item| match item {
            MountItem::ComponentProps { id: c, props } if *c == id => Some(props),
            _ => None,
        })
        .flatten()
        .rfind(|(name, _)| &**name == key)
        .and_then(|(_, value)| value.clone())
}

/// Whether a batch of `batches` changed prop `key` of element `id`.
fn sent(batch: &MountBatch, id: u32, key: &str) -> bool {
    prop(std::slice::from_ref(batch), id, key).is_some()
}

/// Whether `json` is the region `wanted` (`[x, y, width, height]`).
fn is_region(json: Option<&Value>, wanted: [f64; 4]) -> bool {
    json.is_some_and(|region| {
        ["x", "y", "width", "height"]
            .iter()
            .zip(wanted)
            .all(|(key, wanted)| {
                region[key]
                    .as_f64()
                    .is_some_and(|value| (value - wanted).abs() < 1e-4)
            })
    })
}

/// The batches until the camera `id` reads `wanted` of its view.
fn until_region(rx: &Receiver<MountBatch>, id: u32, wanted: [f64; 4]) -> Vec<MountBatch> {
    until(rx, |batch| {
        is_region(
            prop(std::slice::from_ref(batch), id, "scanArea").as_ref(),
            wanted,
        )
    })
}

/// The frames views took in `batches`, as `[x, y, width, height]`.
fn frames(batches: &[MountBatch]) -> Vec<[f32; 4]> {
    batches
        .iter()
        .flat_map(|batch| &batch.items)
        .filter_map(|item| match item {
            MountItem::Frame { frame, .. } => Some([
                frame.origin.x.0,
                frame.origin.y.0,
                frame.size.width.0,
                frame.size.height.0,
            ]),
            _ => None,
        })
        .collect()
}

/// The camera's native view emitting `name` with `data`.
fn native_event(engine: &Engine, id: u32, name: &str, data: Value) {
    engine.control().dispatch_event(
        id,
        EventKind::NativeEvent,
        EventPayload::Native {
            name: name.into(),
            data,
        },
    );
}

/// A scan screen: it scans QR and EAN-13 codes in a square frame, masked
/// around, at the top of a box centered in the camera's view (the frame
/// is not the view's child), shows what it heard, and stops the camera at
/// the first code.
#[component]
fn ScanScreen() -> impl IntoElement {
    let active = signal(true);
    let heard = signal(String::from("Waiting"));
    view()
        .size_full()
        .child(
            scanner_view()
                .flex_1()
                .items_center()
                .justify_center()
                .active(move || active.get())
                .formats(vec![BarcodeFormat::QrCode, BarcodeFormat::Ean13])
                .child(
                    view()
                        .w(px(320.0))
                        .h(px(400.0))
                        .child(scan_area().w(px(320.0)).h(px(320.0)).mask_class("bg-black")),
                )
                .on_scan(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Scan { codes, .. } = event {
                        let code = &codes[0];
                        heard.set(format!(
                            "{} {} at {},{}",
                            code.format.name(),
                            code.raw_value,
                            code.bounding_box.x,
                            code.bounding_box.y
                        ));
                        active.set(false);
                    }
                })
                .on_ready(move |_: &ScannerViewEvent| heard.set("Ready".into()))
                .on_error(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Error { code, .. } = event {
                        heard.set(format!("Error {code}"));
                    }
                }),
        )
        .child(text(move || heard.get()).absolute().bottom(px(0.0)))
}

/// A camera that holds its frame at the first code, and shows the codes
/// in the held frame, and where they moved to.
#[component]
fn HoldAtScan() -> impl IntoElement {
    let paused = signal(false);
    let heard = signal(String::from("Live"));
    view()
        .size_full()
        .child(
            scanner_view()
                .flex_1()
                .paused(move || paused.get())
                .on_scan(move |_: &ScannerViewEvent| paused.set(true))
                .on_paused(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Paused { codes, .. } = event {
                        heard.set(format!("Held {}", codes.len()));
                    }
                })
                .on_paused_layout(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::PausedLayout { codes, .. } = event {
                        heard.set(format!("Moved {}", codes.len()));
                    }
                }),
        )
        .child(text(move || heard.get()))
}

/// A camera whose frame gets its mask and its hint together, at the
/// first code: as an app brings them in once the camera is ready.
#[component]
fn MaskAtScan() -> impl IntoElement {
    let on = signal(false);
    scanner_view()
        .size_full()
        .items_center()
        .justify_center()
        .on_scan(move |_: &ScannerViewEvent| on.set(true))
        .child(
            scan_area()
                .w(px(200.0))
                .h(px(200.0))
                .mask_class(move || on.get().then(|| SharedString::from("bg-black")))
                .child(when(move || on.get(), || text("Hint"))),
        )
}

/// A camera with a scan frame until the first code, then without one.
#[component]
fn FrameUntilScan() -> impl IntoElement {
    let framed = signal(true);
    scanner_view()
        .size_full()
        .on_scan(move |_: &ScannerViewEvent| framed.set(false))
        .child(when(
            move || framed.get(),
            || {
                scan_area()
                    .absolute()
                    .left(px(40.0))
                    .top(px(240.0))
                    .w(px(320.0))
                    .h(px(320.0))
            },
        ))
}

/// A camera whose controls the app sets once it is ready, from what the
/// camera says it can do: the torch on if it has one, zoomed in to 2.5 or
/// as far as it goes, the front camera, no focus on tap.
#[component]
fn Controls() -> impl IntoElement {
    let torch = signal(false);
    let zoom = signal(1.0f32);
    let facing = signal(CameraFacing::Back);
    let tap = signal(true);
    let heard = signal(String::from("Waiting"));
    view()
        .size_full()
        .child(
            scanner_view()
                .flex_1()
                .torch(move || torch.get())
                .zoom(move || zoom.get())
                .facing(move || facing.get())
                .tap_to_focus(move || tap.get())
                .on_ready(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Ready {
                        torch: has_torch,
                        max_zoom,
                        ..
                    } = event
                    {
                        heard.set(format!("Ready {has_torch} {max_zoom}"));
                        torch.set(*has_torch);
                        zoom.set(max_zoom.min(2.5));
                        facing.set(CameraFacing::Front);
                        tap.set(false);
                    }
                }),
        )
        .child(text(move || heard.get()).absolute().bottom(px(0.0)))
}

/// The torch, the zoom, the camera and the focus on tap reach the camera
/// as props; its `ready` tells the app whether it has a torch and how far
/// it zooms, 1 when it does not say.
#[test]
fn the_cameras_controls_reach_it_and_ready_tells_what_it_can_do() {
    let (engine, rx) = start(Root::of::<Controls>(), Os::Android);
    let mounted = until(&rx, |batch| shows(batch, "Waiting"));
    let camera = cameras(&mounted)[0];
    assert_eq!(prop(&mounted, camera, "torch"), Some(json!(false)));
    assert_eq!(prop(&mounted, camera, "zoom"), Some(json!(1.0)));
    assert_eq!(prop(&mounted, camera, "facing"), Some(json!("back")));
    assert_eq!(prop(&mounted, camera, "tapToFocus"), Some(json!(true)));

    native_event(
        &engine,
        camera,
        "ready",
        json!({ "torch": true, "maxZoom": 8.0 }),
    );
    let set = until(&rx, |batch| sent(batch, camera, "facing"));
    assert!(set.iter().any(|b| shows(b, "Ready true 8")));
    assert_eq!(prop(&set, camera, "torch"), Some(json!(true)));
    assert_eq!(prop(&set, camera, "zoom"), Some(json!(2.5)));
    assert_eq!(prop(&set, camera, "facing"), Some(json!("front")));
    assert_eq!(prop(&set, camera, "tapToFocus"), Some(json!(false)));

    // A camera that says nothing: no torch, no zoom.
    native_event(&engine, camera, "ready", json!({}));
    let set = until(&rx, |batch| sent(batch, camera, "zoom"));
    assert!(set.iter().any(|b| shows(b, "Ready false 1")));
    assert_eq!(prop(&set, camera, "zoom"), Some(json!(1.0)));
    assert_eq!(prop(&set, camera, "torch"), Some(json!(false)));
}

/// On Android and iOS the view is the camera: its formats and the place of its
/// scan area reach the camera, its preview's first frame comes back as
/// `onReady`, a code the camera reads as `onScan`, placed in the view,
/// and the app stopping at it stops the camera.
#[test]
fn on_mobile_the_view_is_the_camera_and_reports_the_codes_it_reads() {
    for os in [Os::Android, Os::Ios] {
        scans_on(os);
    }
}

fn scans_on(os: Os) {
    let (engine, rx) = start(Root::of::<ScanScreen>(), os);
    let mounted = until(&rx, |batch| shows(batch, "Waiting"));
    let ids = cameras(&mounted);
    assert_eq!(ids.len(), 1, "{os:?}");
    let camera = ids[0];
    assert_eq!(prop(&mounted, camera, "running"), Some(json!(true)));
    assert_eq!(
        prop(&mounted, camera, "formats"),
        Some(json!(["qr_code", "ean_13"]))
    );
    // The box is centered in the view, the frame at the top of the box.
    let wanted = [0.1, 0.25, 0.8, 0.4];
    let placed = until_region(&rx, camera, wanted);
    assert!(is_region(
        prop(&placed, camera, "scanArea").as_ref(),
        wanted
    ));

    native_event(&engine, camera, "ready", json!({}));
    assert!(
        until(&rx, |batch| shows(batch, "Ready"))
            .iter()
            .any(|b| shows(b, "Ready"))
    );
    native_event(
        &engine,
        camera,
        "scan",
        json!({ "codes": [{
            "rawValue": "https://nsh.dev",
            "format": "qr_code",
            "boundingBox": { "x": 40.0, "y": 220.0, "width": 120.0, "height": 120.0 },
            "points": [
                { "x": 40.0, "y": 220.0 }, { "x": 160.0, "y": 220.0 },
                { "x": 160.0, "y": 340.0 }, { "x": 40.0, "y": 340.0 },
            ],
        }] }),
    );
    let heard = until(&rx, |batch| sent(batch, camera, "running"));
    assert!(
        heard
            .iter()
            .any(|batch| shows(batch, "qr_code https://nsh.dev at 40,220")),
        "{os:?}: onScan heard the code"
    );
    assert_eq!(prop(&heard, camera, "running"), Some(json!(false)));
}

/// The scan area is read where it is laid out: when the phone turns, the
/// view's new shape moves the frame in it (the frame's own place in its
/// parent stays) and the camera reads the frame's new place; with no
/// frame any more, the camera reads the whole view.
#[test]
fn the_area_read_follows_the_frame() {
    let (engine, rx) = start(Root::of::<FrameUntilScan>(), Os::Android);
    let mounted = until(&rx, |batch| {
        !cameras(std::slice::from_ref(batch)).is_empty()
    });
    let camera = cameras(&mounted)[0];
    let placed = until_region(&rx, camera, [0.1, 0.3, 0.8, 0.4]);
    assert!(is_region(
        prop(&placed, camera, "scanArea").as_ref(),
        [0.1, 0.3, 0.8, 0.4]
    ));

    engine.control().resize(size((PORTRAIT.1, PORTRAIT.0)));
    let turned = until_region(&rx, camera, [0.05, 0.6, 0.4, 0.8]);
    assert!(is_region(
        prop(&turned, camera, "scanArea").as_ref(),
        [0.05, 0.6, 0.4, 0.8]
    ));

    native_event(
        &engine,
        camera,
        "scan",
        json!({ "codes": [{
            "rawValue": "x",
            "format": "qr_code",
            "boundingBox": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
            "points": [],
        }] }),
    );
    let gone = until_region(&rx, camera, [0.0, 0.0, 1.0, 1.0]);
    assert!(is_region(
        prop(&gone, camera, "scanArea").as_ref(),
        [0.0, 0.0, 1.0, 1.0]
    ));
}

/// The mask covers the view around the scan area: four views beside the
/// area's sides, reaching the view's longer side out from it, the top and
/// bottom ones across the whole width and the side ones as high as the
/// area, so none overlap. It is the app's look, so it shows where there is
/// no camera too; without `maskClass` there is none.
#[test]
fn the_mask_covers_the_view_around_the_area() {
    for os in [Os::Android, Os::MacOs] {
        let (_engine, rx) = start(Root::of::<ScanScreen>(), os);
        let batches = until(&rx, |_| false);
        let laid = frames(&batches);
        let reach = PORTRAIT.1;
        for wanted in [
            [-reach, -reach, 320.0 + 2.0 * reach, reach],
            [-reach, 320.0, 320.0 + 2.0 * reach, reach],
            [-reach, 0.0, reach, 320.0],
            [320.0, 0.0, reach, 320.0],
        ] {
            assert!(laid.contains(&wanted), "{os:?}: no {wanted:?} in {laid:?}");
        }
    }
    let (_engine, rx) = start(Root::of::<FrameUntilScan>(), Os::Android);
    let laid = frames(&until(&rx, |_| false));
    assert!(!laid.iter().any(|frame| frame[2] >= PORTRAIT.1), "{laid:?}");
}

/// The mask is under the area's children, also when both come in at once:
/// nothing lands over the hint.
#[test]
fn a_mask_coming_with_the_areas_children_stays_under_them() {
    let (engine, rx) = start(Root::of::<MaskAtScan>(), Os::Android);
    let camera = cameras(&until(&rx, |_| false))[0];
    native_event(
        &engine,
        camera,
        "scan",
        json!({ "codes": [{ "rawValue": "x", "format": "qr_code" }] }),
    );
    let batches = until(&rx, |_| false);
    let items: Vec<&MountItem> = batches.iter().flat_map(|batch| &batch.items).collect();
    let hint = items
        .iter()
        .find_map(|item| match item {
            MountItem::Text { id, text, .. } if text.text == "Hint" => Some(*id),
            _ => None,
        })
        .expect("the hint shows");
    let area = items
        .iter()
        .find_map(|item| match item {
            MountItem::Insert { parent, child, .. } if *child == hint => Some(*parent),
            _ => None,
        })
        .expect("the hint is in the area");
    let last = items.iter().rev().find_map(|item| match item {
        MountItem::Insert {
            parent,
            child,
            before: None,
        } if *parent == area => Some(*child),
        _ => None,
    });
    assert_eq!(last, Some(hint), "a view landed over the hint");
}

/// The app pausing the view reaches the camera, and the codes of the
/// frame it holds come back as `onPaused`, none perhaps; placed anew after
/// the view turned, as `onPausedLayout`.
#[test]
fn a_paused_view_tells_the_codes_of_the_frame_it_holds() {
    let (engine, rx) = start(Root::of::<HoldAtScan>(), Os::Android);
    let mounted = until(&rx, |batch| shows(batch, "Live"));
    let camera = cameras(&mounted)[0];
    assert_eq!(prop(&mounted, camera, "paused"), Some(json!(false)));
    let code = json!({
        "rawValue": "x",
        "format": "qr_code",
        "boundingBox": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
        "points": [],
    });
    native_event(&engine, camera, "scan", json!({ "codes": [code] }));
    let paused = until(&rx, |batch| sent(batch, camera, "paused"));
    assert_eq!(prop(&paused, camera, "paused"), Some(json!(true)));

    native_event(&engine, camera, "paused", json!({ "codes": [code, code] }));
    assert!(
        until(&rx, |batch| shows(batch, "Held 2"))
            .iter()
            .any(|b| shows(b, "Held 2"))
    );
    native_event(&engine, camera, "pausedLayout", json!({ "codes": [code] }));
    assert!(
        until(&rx, |batch| shows(batch, "Moved 1"))
            .iter()
            .any(|b| shows(b, "Moved 1"))
    );
    native_event(&engine, camera, "paused", json!({ "codes": [] }));
    assert!(
        until(&rx, |batch| shows(batch, "Held 0"))
            .iter()
            .any(|b| shows(b, "Held 0"))
    );
}

/// `paused` and the camera's running are apart: a paused view stays
/// paused while the camera stops in the background and runs again after,
/// and the codes of the frame it holds reach the app while the camera is
/// stopped.
#[test]
fn a_paused_view_stays_paused_while_the_camera_stops() {
    let (engine, rx) = start(Root::of::<HoldAtScan>(), Os::Android);
    let mounted = until(&rx, |batch| shows(batch, "Live"));
    let camera = cameras(&mounted)[0];
    let code = json!({
        "rawValue": "x",
        "format": "qr_code",
        "boundingBox": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
        "points": [],
    });
    native_event(&engine, camera, "scan", json!({ "codes": [code] }));
    let paused = until(&rx, |batch| sent(batch, camera, "paused"));
    assert_eq!(prop(&paused, camera, "paused"), Some(json!(true)));

    engine
        .control()
        .set_environment(environment(Os::Android, Lifecycle::Background));
    let stopped = until(&rx, |batch| sent(batch, camera, "running"));
    assert_eq!(prop(&stopped, camera, "running"), Some(json!(false)));
    native_event(&engine, camera, "paused", json!({ "codes": [code] }));
    let told = until(&rx, |batch| shows(batch, "Held 1"));
    assert!(told.iter().any(|b| shows(b, "Held 1")));

    engine
        .control()
        .set_environment(environment(Os::Android, Lifecycle::Active));
    let back = until(&rx, |batch| sent(batch, camera, "running"));
    assert_eq!(prop(&back, camera, "running"), Some(json!(true)));
    for batches in [&stopped, &told, &back] {
        assert_eq!(prop(batches, camera, "paused"), None, "paused stays");
    }
}

/// The camera stops while the app is in the background, not while the
/// system only shows something over it, and runs again when it is back.
#[test]
fn the_camera_stops_in_the_background_and_runs_again_after() {
    let (engine, rx) = start(Root::of::<ScanScreen>(), Os::Android);
    let mounted = until(&rx, |batch| shows(batch, "Waiting"));
    let camera = cameras(&mounted)[0];
    for (lifecycle, running) in [
        (Lifecycle::Background, false),
        (Lifecycle::Inactive, true),
        (Lifecycle::Background, false),
        (Lifecycle::Active, true),
    ] {
        engine
            .control()
            .set_environment(environment(Os::Android, lifecycle));
        let changed = until(&rx, |batch| sent(batch, camera, "running"));
        assert_eq!(
            prop(&changed, camera, "running"),
            Some(json!(running)),
            "{lifecycle:?}"
        );
    }
}

/// The camera's errors reach `onError` with their code.
#[test]
fn the_cameras_errors_reach_on_error() {
    let (engine, rx) = start(Root::of::<ScanScreen>(), Os::Android);
    let mounted = until(&rx, |batch| shows(batch, "Waiting"));
    let camera = cameras(&mounted)[0];
    native_event(
        &engine,
        camera,
        "error",
        json!({ "code": "EBUSY", "message": "another app took the camera" }),
    );
    let heard = until(&rx, |batch| shows(batch, "Error EBUSY"));
    assert!(heard.iter().any(|batch| shows(batch, "Error EBUSY")));
}

/// Where there is no camera to scan with, the view makes no camera and
/// reports it unavailable.
#[test]
fn without_a_camera_the_view_reports_it_unavailable() {
    for os in [Os::MacOs, Os::Windows, Os::Linux, Os::Web] {
        let (_engine, rx) = start(Root::of::<ScanScreen>(), os);
        let batches = until(&rx, |batch| {
            shows(batch, "Error ERR_FEATURE_UNAVAILABLE_ON_PLATFORM")
        });
        assert!(
            batches
                .iter()
                .any(|batch| shows(batch, "Error ERR_FEATURE_UNAVAILABLE_ON_PLATFORM")),
            "{os:?}"
        );
        assert!(cameras(&batches).is_empty(), "{os:?}");
    }
}

/// TSX imports the view and the module from `nsh-scanner`, typed, and the
/// camera's native view is the crate's own: names under `nsh/` are NSH's.
#[test]
fn tsx_gets_the_scanner_with_its_props_and_types() {
    let registry = nsh_scanner::__nsh_native_module();
    let declared = declarations(&registry, &[]);
    for wanted in [
        "export declare const ScannerView: ((props: ScannerViewProps) => JSX.Element);",
        "  active?: boolean;",
        "  formats?: (BarcodeFormat)[];",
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
    // The names TS has are those the camera's native view reads.
    for format in [
        BarcodeFormat::QrCode,
        BarcodeFormat::Code128,
        BarcodeFormat::UpcE,
    ] {
        assert!(
            declared.contains(&format!("\"{}\"", format.name())),
            "{format:?}"
        );
    }
    assert!(!is_reserved_component(VIEW_COMPONENT));
}
