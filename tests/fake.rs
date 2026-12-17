//! The fake camera of headless runs (`"nsh-scanner/camera"`), driven as
//! `nsh test` drives it: what the test shows it reaches the app as the
//! view's events, as a device's camera would.

use nsh_core::{element::Root, prelude::*};
use nsh_engine::EngineConfig;
use nsh_scanner::{
    CameraAccess, CameraFacing, DetectedBarcode, Scanner, ScannerViewEvent, scan_area, scanner_view,
};
use nsh_testing::Headless;
use serde_json::{Value, json};

const CAMERA: &str = "nsh-scanner/camera";

/// `codes` as the app hears them: each code's text at its box's center;
/// its bytes in hex when they are not its text's UTF-8, `gs1` for GS1 data
/// and its place among the codes of one content.
fn heard(codes: &[DetectedBarcode]) -> String {
    let at = |code: &DetectedBarcode| {
        let b = code.bounding_box;
        let mut told = code.raw_value.clone();
        if code.bytes != code.raw_value.as_bytes() {
            let hex: Vec<String> = code.bytes.iter().map(|b| format!("{b:02x}")).collect();
            told.push_str(&format!("[{}]", hex.join(" ")));
        }
        if code.gs1 {
            told.push_str(" gs1");
        }
        if let Some(sequence) = code.sequence {
            told.push_str(&format!(
                " {}/{} of {}",
                sequence.index + 1,
                sequence.total,
                sequence.parity
            ));
        }
        format!("{told}@{},{}", b.x + b.width / 2.0, b.y + b.height / 2.0)
    };
    codes.iter().map(at).collect::<Vec<_>>().join(" ")
}

fn button(label: &'static str, press: impl Fn() + 'static) -> impl IntoElement {
    view().on_press(press).child(text(label))
}

/// A camera 400 × 800 points reading QR codes in a frame 200 points
/// square at its middle, writing down what it hears and what the camera
/// can do, with the app's buttons over it to pause it, stop it, light it,
/// zoom it and turn it.
#[component]
fn Screen() -> impl IntoElement {
    let active = signal(true);
    let paused = signal(false);
    let torch = signal(false);
    let zoom = signal(1.0f32);
    let facing = signal(CameraFacing::Back);
    let can = signal(String::new());
    let log = signal(Vec::<String>::new());
    let note = move |what: String| log.update(|log| log.push(what));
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
                .child(scan_area().w(px(200.0)).h(px(200.0)))
                .on_ready(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Ready {
                        torch: lit,
                        max_zoom,
                        ..
                    } = event
                    {
                        can.set(format!("torch {lit}, zoom {max_zoom}"));
                    }
                    note("ready".into());
                })
                .on_scan(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Scan { codes, .. } = event {
                        note(format!("scan {}", heard(codes)));
                    }
                })
                .on_paused(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Paused { codes, .. } = event {
                        note(format!("paused {}", heard(codes)));
                    }
                })
                .on_paused_layout(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::PausedLayout { codes, .. } = event {
                        note(format!("moved {}", heard(codes)));
                    }
                })
                .on_error(move |event: &ScannerViewEvent| {
                    if let ScannerViewEvent::Error { code, .. } = event {
                        note(format!("error {code}"));
                    }
                }),
        )
        .child(
            view()
                .absolute()
                .top(px(0.0))
                .flex_row()
                .child(button("Pause", move || paused.set(true)))
                .child(button("Go on", move || paused.set(false)))
                .child(button("Stop", move || active.set(false)))
                .child(button("Start", move || active.set(true)))
                .child(button("Light", move || torch.set(true)))
                .child(button("Zoom", move || zoom.set(10.0)))
                .child(button("Front", move || facing.set(CameraFacing::Front)))
                .child(button("Back", move || facing.set(CameraFacing::Back))),
        )
        .child(text(move || can.get()).absolute().top(px(40.0)))
        .child(
            text(move || log.get().join("; "))
                .absolute()
                .bottom(px(0.0)),
        )
}

fn start() -> Headless {
    let config = EngineConfig {
        viewport: Size::new(px(400.0), px(800.0)),
        ui_sets: vec![nsh_scanner::__nsh_native_module()],
        ..EngineConfig::new(Root::of::<Screen>())
    };
    Headless::start(config).unwrap()
}

/// Asks the fake `method` with `args`.
fn fake(app: &mut Headless, method: &str, args: Value) -> Result<Value, String> {
    let args = args.as_array().cloned().unwrap_or_default();
    app.call_fake(CAMERA, method, &args)
}

/// Waits until what the app wrote down so far is `wanted`, all of it.
fn log_is(app: &mut Headless, wanted: &str) {
    if let Err(error) = app.wait_for(&format!("text:{wanted}")) {
        panic!("the app did not hear {wanted:?}: {error}");
    }
}

/// The camera runs as on a device whose user allowed it: it tells the
/// codes it reads when they come into view, once while they stay, in the
/// formats read and in the frame only. A code the test leaves unplaced is
/// at the frame's middle.
#[test]
fn a_running_camera_tells_the_codes_it_reads_once() {
    let mut app = start();
    log_is(&mut app, "ready");
    let at =
        |x: f32, y: f32| json!({ "x": x - 20.0, "y": y - 20.0, "width": 40.0, "height": 40.0 });
    fake(
        &mut app,
        "show",
        json!([[
            { "rawValue": "a" },
            { "rawValue": "4006381333931", "format": "ean_13" },
            { "rawValue": "outside", "boundingBox": at(50.0, 50.0) },
        ]]),
    )
    .unwrap();
    log_is(&mut app, "ready; scan a@200,400");
    fake(
        &mut app,
        "show",
        json!([[{ "rawValue": "a" }, { "rawValue": "b", "boundingBox": at(150.0, 350.0) }]]),
    )
    .unwrap();
    log_is(&mut app, "ready; scan a@200,400; scan b@150,350");
    // Out of view, then back: new again.
    fake(
        &mut app,
        "show",
        json!([[{ "rawValue": "b", "boundingBox": at(150.0, 350.0) }]]),
    )
    .unwrap();
    fake(&mut app, "show", json!([[{ "rawValue": "a" }]])).unwrap();
    log_is(
        &mut app,
        "ready; scan a@200,400; scan b@150,350; scan a@200,400",
    );

    let refused = fake(&mut app, "show", json!([[{ "format": "qr_code" }]])).unwrap_err();
    assert!(refused.contains("rawValue"), "{refused}");
    assert_eq!(
        fake(&mut app, "views", json!([])).unwrap(),
        json!([{
            "running": true,
            "paused": false,
            "formats": ["qr_code"],
            "torch": false,
            "zoom": 1.0,
            "facing": "back",
            "tapToFocus": true,
        }])
    );
}

/// A code the test shows has the bytes, GS1 data and place among the
/// codes of one content it gives, its text's UTF-8 when it gives none; two
/// codes of one text in other bytes are two codes.
#[test]
fn a_shown_code_holds_the_bytes_it_is_given() {
    let mut app = start();
    log_is(&mut app, "ready");
    fake(
        &mut app,
        "show",
        json!([[
            { "rawValue": "x", "bytes": [0xff] },
            { "rawValue": "x" },
            { "rawValue": "0109501101530003", "gs1": true },
            { "rawValue": "p", "sequence": { "index": 1, "total": 3, "parity": 90 } },
        ]]),
    )
    .unwrap();
    log_is(
        &mut app,
        "ready; scan x[ff]@200,400 x@200,400 0109501101530003 gs1@200,400 p 2/3 of 90@200,400",
    );
    for wrong in [
        json!({ "rawValue": "x", "bytes": [256] }),
        json!({ "rawValue": "x", "bytes": "ff" }),
        json!({ "rawValue": "x", "sequence": { "index": 3, "total": 3, "parity": 0 } }),
    ] {
        let refused = fake(&mut app, "show", json!([[wrong]])).unwrap_err();
        assert!(refused.contains("bytes"), "{refused}");
    }
}

/// A pause holds what the camera saw last and tells its codes; what the
/// camera sees meanwhile is not read, a turn places the held codes anew,
/// and after the pause every code in view is new. A camera started while
/// paused is ready once the pause ends.
#[test]
fn a_pause_holds_what_the_camera_saw_last() {
    let mut app = start();
    fake(&mut app, "show", json!([[{ "rawValue": "a" }]])).unwrap();
    app.press("Pause").unwrap();
    log_is(&mut app, "ready; scan a@200,400; paused a@200,400");
    fake(
        &mut app,
        "show",
        json!([[{ "rawValue": "a" }, { "rawValue": "b" }]]),
    )
    .unwrap();
    let turned = json!([[{ "rawValue": "a", "boundingBox": { "x": 380.0, "y": 180.0, "width": 40.0, "height": 40.0 } }]]);
    fake(&mut app, "layout", turned).unwrap();
    log_is(
        &mut app,
        "ready; scan a@200,400; paused a@200,400; moved a@400,200",
    );

    // Stopped and started while paused: ready when it goes on.
    app.press("Stop").unwrap();
    app.press("Start").unwrap();
    app.press("Go on").unwrap();
    log_is(
        &mut app,
        "ready; scan a@200,400; paused a@200,400; moved a@400,200; ready; scan a@200,400 b@200,400",
    );
    let refused = fake(&mut app, "layout", json!([[]])).unwrap_err();
    assert!(refused.contains("no paused ScannerView"), "{refused}");
}

/// A failing camera stops and says why, until the app starts it again;
/// one the user does not allow says `EACCES`, and asking the user takes
/// the answer the test set.
#[test]
fn a_camera_fails_or_waits_for_the_user() {
    let mut app = start();
    log_is(&mut app, "ready");
    fake(&mut app, "fail", json!(["EBUSY"])).unwrap();
    log_is(&mut app, "ready; error EBUSY");
    assert_eq!(
        fake(&mut app, "views", json!([])).unwrap()[0]["running"],
        json!(false)
    );
    fake(&mut app, "show", json!([[{ "rawValue": "a" }]])).unwrap();
    assert!(
        fake(&mut app, "fail", json!(["EIO"])).is_err(),
        "no camera runs"
    );
    app.press("Stop").unwrap();
    app.press("Start").unwrap();
    log_is(&mut app, "ready; error EBUSY; ready; scan a@200,400");

    fake(&mut app, "access", json!(["denied"])).unwrap();
    assert_eq!(Scanner::access(), CameraAccess::Denied);
    app.press("Stop").unwrap();
    app.press("Start").unwrap();
    log_is(
        &mut app,
        "ready; error EBUSY; ready; scan a@200,400; error EACCES",
    );

    fake(&mut app, "access", json!(["notDetermined"])).unwrap();
    fake(&mut app, "answer", json!(["granted"])).unwrap();
    app.press("Stop").unwrap();
    app.press("Start").unwrap();
    log_is(
        &mut app,
        "ready; error EBUSY; ready; scan a@200,400; error EACCES; ready; scan a@200,400",
    );
    assert_eq!(Scanner::access(), CameraAccess::Granted);

    // An app built without the camera's permission: not the user's answer.
    fake(&mut app, "access", json!(["undeclared"])).unwrap();
    assert_eq!(Scanner::access(), CameraAccess::Undeclared);
    app.press("Stop").unwrap();
    app.press("Start").unwrap();
    log_is(
        &mut app,
        "ready; error EBUSY; ready; scan a@200,400; error EACCES; ready; scan a@200,400; \
         error ERR_PERMISSION_UNDECLARED",
    );
}

/// Waits until the app shows `wanted` of what the camera can do.
fn can_is(app: &mut Headless, wanted: &str) {
    if let Err(error) = app.wait_for(&format!("text:{wanted}")) {
        panic!("the app did not show {wanted:?}: {error}");
    }
}

/// `field` of the first view's camera, as the fake reports it.
fn view_field(app: &mut Headless, field: &str) -> Value {
    fake(app, "views", json!([])).unwrap()[0][field].clone()
}

/// The fake device's back camera has a light and zooms to 4: the torch
/// lights it, a zoom goes no further, and `onReady` says both. The front
/// camera has no light; turning to it starts the camera anew, every code
/// new again. Without a front camera, turning to it fails until the view
/// turns back.
#[test]
fn the_torch_zoom_and_front_camera_work_as_the_device_lets_them() {
    let mut app = start();
    log_is(&mut app, "ready");
    can_is(&mut app, "torch true, zoom 4");
    app.press("Light").unwrap();
    app.press("Zoom").unwrap();
    app.wait_for("text:Zoom").unwrap();
    assert_eq!(view_field(&mut app, "torch"), json!(true));
    assert_eq!(view_field(&mut app, "zoom"), json!(4.0));

    fake(&mut app, "show", json!([[{ "rawValue": "a" }]])).unwrap();
    log_is(&mut app, "ready; scan a@200,400");
    app.press("Front").unwrap();
    log_is(&mut app, "ready; scan a@200,400; ready; scan a@200,400");
    can_is(&mut app, "torch false, zoom 4");
    assert_eq!(view_field(&mut app, "facing"), json!("front"));
    assert_eq!(view_field(&mut app, "torch"), json!(false));

    fake(&mut app, "show", json!([[]])).unwrap();
    fake(
        &mut app,
        "device",
        json!([{ "front": false, "maxZoom": 2.0 }]),
    )
    .unwrap();
    app.press("Back").unwrap();
    log_is(
        &mut app,
        "ready; scan a@200,400; ready; scan a@200,400; ready",
    );
    can_is(&mut app, "torch true, zoom 2");
    assert_eq!(view_field(&mut app, "zoom"), json!(2.0));
    app.press("Front").unwrap();
    log_is(
        &mut app,
        "ready; scan a@200,400; ready; scan a@200,400; ready; error ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
    );
    assert_eq!(view_field(&mut app, "running"), json!(false));
    app.press("Back").unwrap();
    log_is(
        &mut app,
        "ready; scan a@200,400; ready; scan a@200,400; ready; error ERR_FEATURE_UNAVAILABLE_ON_PLATFORM; ready",
    );

    let refused = fake(&mut app, "device", json!([{ "maxZoom": 0.5 }])).unwrap_err();
    assert!(refused.contains("maxZoom"), "{refused}");
}
