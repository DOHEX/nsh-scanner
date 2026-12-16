//! The scanner on iOS.
//!
//! The camera is AVFoundation's: one `AVCaptureSession` per element, its
//! back or front wide-angle camera's frames shown by an
//! `AVCaptureVideoPreviewLayer` that fills the element as a viewfinder
//! does (`resizeAspectFill`), and handed, on a queue of their own, to the
//! element's [`Pipeline`] by an `AVCaptureVideoDataOutput` delegate
//! ([`FrameDelegate`]). The frames are `420f` (full-range biplanar
//! YCbCr) at 1280 × 720, upright as the phone held upright shows them and
//! never mirrored; the turn the interface's orientation adds, and the
//! front camera's mirror, go to Rust with each frame, as on Android. The
//! picture of the frame a pause holds is shown over the preview in a
//! `UIImageView`, turned and mirrored as the preview shows frames.
//!
//! Everything but the frames is the main thread's: the element's state
//! ([`State`]), found by its handle from the callbacks of AVFoundation's
//! queues, which come back to the main queue. The session is configured,
//! started and stopped on a serial queue of its own, as AVFoundation asks:
//! `startRunning` blocks. A session that starts for a decision taken back
//! since is stopped at once.
//!
//! The camera's permission is `AVCaptureDevice`'s, asked when the element
//! first runs the camera. Without `NSCameraUsageDescription` in the app's
//! Info.plist the system would end the app for asking: the element
//! reports `ERR_PERMISSION_UNDECLARED` instead (an app `nsh` builds has
//! it, from the crate's metadata).

use std::{
    cell::RefCell,
    collections::HashMap,
    future::poll_fn,
    panic::{self, AssertUnwindSafe},
    ptr::NonNull,
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
    task::{Poll, Waker},
    time::Instant,
};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained, DispatchTime};
use nsh_core::JsonValue;
use nsh_platform_ios::{ComponentContext, Components, NativeComponent};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureDevicePosition, AVCaptureDeviceTypeBuiltInWideAngleCamera, AVCaptureExposureMode,
    AVCaptureFocusMode, AVCaptureOutput, AVCaptureSession, AVCaptureSessionErrorKey,
    AVCaptureSessionInterruptionReason, AVCaptureSessionInterruptionReasonKey,
    AVCaptureSessionPreset1280x720, AVCaptureSessionRuntimeErrorNotification,
    AVCaptureSessionWasInterruptedNotification, AVCaptureTorchMode, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVCaptureVideoPreviewLayer,
    AVLayerVideoGravityResizeAspectFill, AVMediaTypeVideo,
};
use objc2_core_foundation::{CFData, CFRetained, CFString, CGPoint, CGRect};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
};
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{
    CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount,
    CVPixelBufferGetWidthOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, kCVReturnSuccess,
};
use objc2_foundation::{
    NSBundle, NSDictionary, NSError, NSNotification, NSNotificationCenter, NSNumber,
    NSOperationQueue, NSString,
};
use objc2_quartz_core::CATransaction;
use objc2_ui_kit::{
    UIDevice, UIDeviceOrientationDidChangeNotification, UIImage, UIImageOrientation, UIImageView,
    UIInterfaceOrientation, UIResponder, UITapGestureRecognizer, UIView, UIViewContentMode,
};

use crate::{
    image::{LumaImage, Rotation},
    module::CameraAccess,
    orientation::{self, Interface},
    picture::Chroma,
    pipeline::{Config, Feeder, Pipeline, Report},
    throttle::{self, Throttle},
    view::{BUSY, DENIED, FAILED, UNAVAILABLE, UNDECLARED, VIEW_COMPONENT},
    wire,
};

/// The most a camera zooms in, whatever its format allows: past this its
/// digital zoom only blurs the codes.
const MAX_ZOOM: f64 = 10.0;

/// How long a tap's focus holds before the camera focuses on its own
/// again, in milliseconds.
const FOCUS_HOLD_MS: u64 = 4000;

/// The Info.plist key the system shows when it asks for the camera.
const USAGE_DESCRIPTION: &str = "NSCameraUsageDescription";

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// The log of frames that were not read: a camera that fails does so on
/// every frame, 30 times a second.
static FRAME_FAILURES: Throttle = Throttle::new(throttle::EVERY);

thread_local! {
    /// The state of each element, by its handle, for what comes back to
    /// the main queue: an element's callbacks find nothing once it is gone.
    static SCANNERS: RefCell<HashMap<i64, Weak<RefCell<State>>>> = RefCell::default();
}

/// Logs, at most once in [`throttle::EVERY`], that a frame was not read.
fn frame_failed(error: &dyn std::fmt::Display) {
    if let Some(held) = FRAME_FAILURES.pass(Instant::now()) {
        if held == 0 {
            log::warn!("nsh-scanner: a frame was not read: {error}");
        } else {
            log::warn!(
                "nsh-scanner: a frame was not read: {error} ({held} more not read since the last \
                 message)"
            );
        }
    }
}

/// Runs `f` with the state of element `handle`, if it is still there and
/// not in use already (a callback of UIKit's inside one of its own).
/// Main thread.
fn with_state(handle: i64, f: impl FnOnce(&mut State)) {
    let Some(state) = SCANNERS.with_borrow(|all| all.get(&handle).and_then(Weak::upgrade)) else {
        return;
    };
    match state.try_borrow_mut() {
        Ok(mut state) => f(&mut state),
        Err(_) => log::warn!("nsh-scanner: the camera's state was in use; a callback was left"),
    }
}

/// Runs `f` with element `handle`'s state on the main queue's next turn.
fn on_main(handle: i64, f: impl FnOnce(&mut State) + Send + 'static) {
    DispatchQueue::main().exec_async(move || with_state(handle, f));
}

/// A value AVFoundation's objects are, handed to the session's queue:
/// sessions and devices are safe to use from another thread, one at a
/// time, as Apple's samples do.
struct Sent<T>(T);

// SAFETY: see the type; only the session's serial queue and the main
// thread touch them, never at once for the same configuration.
unsafe impl<T> Send for Sent<T> {}

/// Registers the scanner's view on `components`.
pub(crate) fn register(components: &Components) {
    components.register(
        VIEW_COMPONENT,
        Rc::new(|context: ComponentContext| -> Box<dyn NativeComponent> {
            let mtm = MainThreadMarker::new()
                .expect("nsh-scanner: components are made on the main thread");
            match Scanner::new(mtm, &context) {
                Ok(scanner) => Box::new(scanner),
                // No decoding thread: the camera has nothing to read its
                // frames, so the view reports it rather than the app
                // ending.
                Err(error) => {
                    log::error!("nsh-scanner: the decoding thread did not start: {error}");
                    context.emit(
                        "error",
                        wire::error_json(
                            FAILED,
                            &format!("the scanner's decoding thread did not start: {error}"),
                        ),
                    );
                    Box::new(Empty(UIView::new(mtm)))
                }
            }
        }),
    );
}

/// How the view shows the camera's frames, which the frames' queue reads
/// with each frame.
#[derive(Debug, Clone, Copy)]
struct Shown {
    /// The turn that stands a frame upright on the display.
    rotation: Rotation,
    /// The view's size, in points.
    view: (f32, f32),
    /// The view shows frames left for right (the front camera's).
    mirrored: bool,
}

/// What the main thread and the frames' queue share.
struct Live {
    /// The number of the camera's current start: frames of another are
    /// left.
    start: AtomicU64,
    shown: Mutex<Shown>,
    /// The view holds a frame: frames are not offered.
    paused: AtomicBool,
    /// The main thread wants to hear of the next frame: the first one of
    /// a start (the element is ready), or the first after a pause (the
    /// frame held goes).
    note: AtomicBool,
}

impl Live {
    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// An open camera: its session and device, and what reads its frames.
struct Camera {
    session: Retained<AVCaptureSession>,
    device: Retained<AVCaptureDevice>,
    output: Retained<AVCaptureVideoDataOutput>,
    _delegate: Retained<FrameDelegate>,
}

/// What the session's queue found once the camera started.
struct Opened {
    camera: Camera,
    torch: bool,
    max_zoom: f64,
}

/// Why the camera did not start: an error code and the words for it.
type Failure = (&'static str, String);

/// The element's state, on the main thread.
struct State {
    handle: i64,
    mtm: MainThreadMarker,
    context: ComponentContext,
    view: Retained<CameraView>,
    preview: Retained<AVCaptureVideoPreviewLayer>,
    /// The frame held, over the preview.
    still: Retained<UIImageView>,
    /// The picture of the frame held, as the camera stores it.
    picture: Option<CFRetained<CGImage>>,
    pipeline: Pipeline,
    config: Config,
    live: Arc<Live>,
    /// Configures, starts and stops the session.
    sessions: DispatchRetained<DispatchQueue>,
    /// Where the frames come.
    frames: DispatchRetained<DispatchQueue>,
    /// The session being opened or open, and its camera once it started.
    session: Option<Retained<AVCaptureSession>>,
    camera: Option<Arc<Mutex<Sent<Camera>>>>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    orientations: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,

    /// The element runs the camera.
    running: bool,
    /// Changes with each start and stop of the element: a permission
    /// answered after a stop opens nothing.
    runs: u64,
    /// An error closed the camera: it stays closed until the element runs
    /// it again, or `facing` changes.
    failed: bool,
    /// Whether the camera was last opened, rather than closed.
    open: bool,
    /// Changes with each open and close: what comes back for an earlier
    /// one is left.
    starts: u64,
    /// The camera showed its first frame: the element was told it is
    /// ready.
    ready: bool,
    /// The element holds a frame, pause `pause` of the pipeline's.
    held: bool,
    pause: u64,
    front: bool,
    torch: bool,
    zoom: f64,
    tap_to_focus: bool,
    /// What the open camera can do.
    has_torch: bool,
    max_zoom: f64,
    /// Changes with each tap's focus: an earlier tap's end does nothing.
    focusing: Arc<AtomicU64>,
}

/// An element's camera.
struct Scanner {
    view: Retained<CameraView>,
    state: Rc<RefCell<State>>,
}

impl Scanner {
    fn new(mtm: MainThreadMarker, context: &ComponentContext) -> std::io::Result<Self> {
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        let told = context.clone();
        let pipeline = Pipeline::start(move |report| match report {
            Report::Scan(codes) => told.emit("scan", wire::scan_json(&codes)),
            Report::Still {
                pause,
                rgba,
                width,
                height,
            } => {
                let picture = CFData::from_bytes(rgba);
                let picture = Sent(picture);
                on_main(handle, move |state| {
                    let picture = picture;
                    state.show_still(pause, &picture.0, (width, height));
                });
            }
            Report::Held(codes) => told.emit("paused", wire::scan_json(&codes)),
            Report::HeldLayout(codes) => told.emit("pausedLayout", wire::scan_json(&codes)),
        })?;

        let view = CameraView::new(mtm, handle);
        // SAFETY: AVFoundation's documented initializer and properties, on
        // the main thread.
        let preview = unsafe {
            let preview = AVCaptureVideoPreviewLayer::new();
            if let Some(fill) = AVLayerVideoGravityResizeAspectFill {
                preview.setVideoGravity(fill);
            }
            preview
        };
        view.layer().addSublayer(&preview);
        let still = UIImageView::initWithFrame(UIImageView::alloc(mtm), view.bounds());
        still.setContentMode(UIViewContentMode::ScaleAspectFill);
        still.setClipsToBounds(true);
        still.setHidden(true);
        view.addSubview(&still);
        view.setClipsToBounds(true);
        // The element is the accessible one: it carries the app's label.
        // SAFETY: UIAccessibility's documented property, on the main thread.
        let _: () = unsafe { msg_send![&*view, setAccessibilityElementsHidden: true] };
        // SAFETY: UIKit's documented initializer; the view, which has the
        // action, holds the recognizer that targets it.
        let tap = unsafe {
            UITapGestureRecognizer::initWithTarget_action(
                UITapGestureRecognizer::alloc(mtm),
                Some(&view),
                Some(sel!(tapped:)),
            )
        };
        // Taps reach the app's views as ever; the camera only listens.
        tap.setCancelsTouchesInView(false);
        view.addGestureRecognizer(&tap);

        let state = Rc::new(RefCell::new(State {
            handle,
            mtm,
            context: context.clone(),
            view: view.clone(),
            preview,
            still,
            picture: None,
            pipeline,
            config: Config::default(),
            live: Arc::new(Live {
                start: AtomicU64::new(0),
                shown: Mutex::new(Shown {
                    rotation: Rotation::Upright,
                    view: (0.0, 0.0),
                    mirrored: false,
                }),
                paused: AtomicBool::new(false),
                note: AtomicBool::new(false),
            }),
            sessions: DispatchQueue::new("nsh-scanner.session", None),
            frames: DispatchQueue::new("nsh-scanner.frames", None),
            session: None,
            camera: None,
            observers: Vec::new(),
            orientations: None,
            running: false,
            runs: 0,
            failed: false,
            open: false,
            starts: 0,
            ready: false,
            held: false,
            pause: 0,
            front: false,
            torch: false,
            zoom: 1.0,
            tap_to_focus: true,
            has_torch: false,
            max_zoom: 1.0,
            focusing: Arc::default(),
        }));
        SCANNERS.with_borrow_mut(|all| all.insert(handle, Rc::downgrade(&state)));
        state.borrow_mut().watch_orientation();
        Ok(Self { view, state })
    }
}

impl NativeComponent for Scanner {
    fn view(&self) -> &UIView {
        &self.view
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            log::error!("nsh-scanner: the camera's state was in use; prop `{name}` was left");
            return;
        };
        state.set_prop(name, value);
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        let handle = self.state.borrow().handle;
        SCANNERS.with_borrow_mut(|all| all.remove(&handle));
        let mut state = self.state.borrow_mut();
        state.running = false;
        state.runs += 1;
        state.close();
        if let Some(observer) = state.orientations.take() {
            // SAFETY: Foundation's documented method, with the observer it
            // returned.
            unsafe {
                NSNotificationCenter::defaultCenter().removeObserver(observer.as_ref());
            }
            UIDevice::currentDevice(state.mtm).endGeneratingDeviceOrientationNotifications();
        }
    }
}

impl State {
    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        match name {
            "running" => {
                let on = value.and_then(JsonValue::as_bool).unwrap_or(false);
                if on != self.running {
                    self.running = on;
                    self.runs += 1;
                    self.pipeline.reset();
                    if on {
                        self.failed = false;
                        self.start();
                    }
                    self.update();
                }
            }
            "paused" => {
                let paused = value.and_then(JsonValue::as_bool).unwrap_or(false);
                self.pause = self.pipeline.pause(paused);
                self.held = paused;
                self.live.paused.store(paused, Ordering::Release);
                if !paused {
                    if self.camera.is_some() {
                        // The frame held goes with the next frame shown.
                        self.live.note.store(true, Ordering::Release);
                    } else {
                        self.hide_still();
                    }
                }
            }
            "formats" => {
                self.config.formats = wire::formats_of(value);
                self.pipeline.configure(self.config.clone());
            }
            "scanArea" => {
                self.config.scan_area = wire::region_of(value);
                self.pipeline.configure(self.config.clone());
            }
            "torch" => {
                self.torch = value.and_then(JsonValue::as_bool).unwrap_or(false);
                self.apply_controls();
            }
            "zoom" => {
                self.zoom = value.and_then(JsonValue::as_f64).unwrap_or(1.0);
                self.apply_controls();
            }
            "facing" => {
                let front = wire::facing_of(value) == crate::CameraFacing::Front;
                if front != self.front {
                    self.front = front;
                    // The other camera may be there when this one was not.
                    self.failed = false;
                    if self.open {
                        self.close();
                    }
                    self.laid_out();
                    self.update();
                }
            }
            "tapToFocus" => {
                self.tap_to_focus = value.and_then(JsonValue::as_bool).unwrap_or(true);
            }
            _ => {}
        }
    }

    /// The element runs the camera: asks for it if the user was not
    /// asked yet; tells the element if it may not use it.
    fn start(&mut self) {
        match access() {
            CameraAccess::Granted => {}
            CameraAccess::NotDetermined => {
                let (handle, runs) = (self.handle, self.runs);
                ask(move |granted| {
                    on_main(handle, move |state| {
                        if state.runs != runs {
                            return;
                        }
                        if granted {
                            state.update();
                        } else {
                            state.refused();
                        }
                    });
                });
            }
            CameraAccess::Undeclared => {
                log::error!(
                    "nsh-scanner: the app's Info.plist has no {USAGE_DESCRIPTION}; nsh adds it from \
                     the crate's metadata when it builds the app"
                );
                self.fail(
                    UNDECLARED,
                    "the app does not declare the camera's permission".into(),
                );
            }
            CameraAccess::Unavailable => {
                self.fail(UNAVAILABLE, "there is no camera to scan with here".into());
            }
            _ => self.refused(),
        }
    }

    fn refused(&mut self) {
        log::info!("nsh-scanner: the user does not let the app use the camera");
        self.fail(
            DENIED,
            "the user does not let the app use the camera".into(),
        );
    }

    /// Tells the element the camera failed, and keeps it closed until the
    /// element runs it again.
    fn fail(&mut self, code: &'static str, message: String) {
        if code == FAILED {
            log::error!("nsh-scanner: the camera failed: {message}");
        }
        self.failed = true;
        self.update();
        self.context.emit("error", wire::error_json(code, &message));
    }

    /// Opens or closes the camera as the element and the permission now
    /// say.
    fn update(&mut self) {
        let wanted = self.running && !self.failed && authorized();
        if wanted == self.open {
            return;
        }
        if wanted {
            self.open();
        } else {
            self.close();
        }
    }

    /// Opens the camera the element faces, on the session's queue.
    fn open(&mut self) {
        self.open = true;
        self.starts += 1;
        let start = self.starts;
        self.ready = false;
        self.live.start.store(start, Ordering::Release);
        self.live.note.store(true, Ordering::Release);
        // SAFETY: AVFoundation's documented initializer; the preview layer
        // shows the session from now on.
        let session = unsafe { AVCaptureSession::new() };
        unsafe { self.preview.setSession(Some(&session)) };
        self.observe(&session, start);
        self.session = Some(session.clone());
        let delegate = FrameDelegate::new(FrameIvars {
            live: self.live.clone(),
            feeder: self.pipeline.feeder(),
            start,
            handle: self.handle,
        });
        let (handle, front) = (self.handle, self.front);
        let (session, delegate, frames) =
            (Sent(session), Sent(delegate), Sent(self.frames.clone()));
        self.sessions.exec_async(move || {
            let (session, delegate, frames) = (session, delegate, frames);
            let opened = configure(session.0, delegate.0, &frames.0, front);
            let opened = opened.map(Sent);
            on_main(handle, move |state| state.opened(start, opened));
        });
    }

    /// The session's queue started the camera of start `start`, or did
    /// not.
    fn opened(&mut self, start: u64, opened: Result<Sent<Opened>, Failure>) {
        if start != self.starts {
            // Closed or opened anew since: stopped at once.
            if let Ok(opened) = opened {
                self.sessions.exec_async(move || {
                    let opened = opened;
                    stop(&opened.0.camera);
                });
            }
            return;
        }
        match opened {
            Ok(Sent(opened)) => {
                self.has_torch = opened.torch;
                self.max_zoom = opened.max_zoom;
                self.camera = Some(Arc::new(Mutex::new(Sent(opened.camera))));
                self.laid_out();
                self.apply_controls();
            }
            Err((code, message)) => self.fail(code, message),
        }
    }

    /// Closes the camera: the session stops on its queue.
    fn close(&mut self) {
        self.open = false;
        self.starts += 1;
        self.ready = false;
        self.live.start.store(self.starts, Ordering::Release);
        self.focusing.fetch_add(1, Ordering::AcqRel);
        let center = NSNotificationCenter::defaultCenter();
        for observer in self.observers.drain(..) {
            // SAFETY: Foundation's documented method, with the observer it
            // returned.
            unsafe { center.removeObserver(observer.as_ref()) };
        }
        // SAFETY: AVFoundation's documented property, on the main thread.
        unsafe { self.preview.setSession(None) };
        self.session = None;
        if let Some(camera) = self.camera.take() {
            let camera = Sent(camera);
            self.sessions.exec_async(move || {
                let camera = camera;
                let camera = lock(&camera.0);
                stop(&camera.0);
            });
        }
        if !self.held {
            self.hide_still();
        }
    }

    /// Hears the session's errors and interruptions.
    fn observe(&mut self, session: &AVCaptureSession, start: u64) {
        let center = NSNotificationCenter::defaultCenter();
        let main = NSOperationQueue::mainQueue();
        let handle = self.handle;
        let failed = RcBlock::new(move |notification: NonNull<NSNotification>| {
            // SAFETY: the notification Foundation hands the block.
            let notification = unsafe { notification.as_ref() };
            let message = runtime_error(notification);
            with_state(handle, |state| {
                if state.starts == start {
                    state.fail(FAILED, message);
                }
            });
        });
        let interrupted = RcBlock::new(move |notification: NonNull<NSNotification>| {
            // SAFETY: the notification Foundation hands the block.
            let notification = unsafe { notification.as_ref() };
            let Some(failure) = interruption(notification) else {
                return;
            };
            with_state(handle, |state| {
                if state.starts == start {
                    state.fail(failure.0, failure.1);
                }
            });
        });
        // SAFETY: Foundation's documented method; the blocks run on the
        // main queue, and the observers are removed when the camera closes.
        unsafe {
            for (name, block) in [
                (AVCaptureSessionRuntimeErrorNotification, &failed),
                (AVCaptureSessionWasInterruptedNotification, &interrupted),
            ] {
                let observer = center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    Some(session),
                    Some(&main),
                    block,
                );
                self.observers.push(observer);
            }
        }
    }

    /// Hears the device turn, which a half turn of the view does not tell
    /// by its size.
    fn watch_orientation(&mut self) {
        UIDevice::currentDevice(self.mtm).beginGeneratingDeviceOrientationNotifications();
        let handle = self.handle;
        let turned = RcBlock::new(move |_: NonNull<NSNotification>| {
            // The interface turns after the device: looked at on the next
            // turn of the main queue.
            on_main(handle, State::laid_out);
        });
        // SAFETY: Foundation's documented method; the block runs on the
        // main queue, and the observer is removed with the element.
        let observer = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(UIDeviceOrientationDidChangeNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &turned,
            )
        };
        self.orientations = Some(observer);
    }

    /// The view was laid out, or turned: the preview and the frame held
    /// fill it, upright, and Rust hears how it shows frames.
    fn laid_out(&mut self) {
        let bounds = self.view.bounds();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.preview.setFrame(bounds);
        CATransaction::commit();
        self.still.setFrame(bounds);
        let interface = Interface::from_raw(
            self.view
                .window()
                .and_then(|window| window.windowScene())
                .map_or(UIInterfaceOrientation::Portrait, |scene| {
                    // effectiveGeometry's is iOS 16's; NSH runs on 15.
                    #[allow(deprecated)]
                    scene.interfaceOrientation()
                })
                .0,
        );
        // SAFETY: AVFoundation's documented properties, on the main thread;
        // the orientation is set only where the connection takes it.
        #[allow(deprecated)] // videoRotationAngle is iOS 17's; NSH runs on 15.
        unsafe {
            if let Some(connection) = self.preview.connection()
                && connection.isVideoOrientationSupported()
            {
                connection.setVideoOrientation(objc2_av_foundation::AVCaptureVideoOrientation(
                    interface.video_orientation(),
                ));
            }
        }
        let shown = Shown {
            rotation: orientation::rotation(interface, self.front),
            view: (bounds.size.width as f32, bounds.size.height as f32),
            mirrored: self.front,
        };
        *self.live.shown() = shown;
        self.pipeline
            .feeder()
            .view_changed(shown.rotation, shown.view);
        self.place_still();
    }

    /// The camera showed a frame of start `start`: the element is ready
    /// at the first one, and the frame held goes at the first after a
    /// pause.
    fn frame_shown(&mut self, start: u64) {
        if start != self.starts || self.camera.is_none() || self.held {
            // A frame shown while held lands under the frame held; the end
            // of the pause asks again.
            return;
        }
        self.hide_still();
        if !self.ready {
            self.ready = true;
            self.context.emit(
                "ready",
                wire::ready_json(self.has_torch, self.max_zoom as f32),
            );
        }
    }

    /// Shows over the preview the frame pause `pause` holds: `size`
    /// pixels as the camera stores them, four bytes of RGBA each. Nothing
    /// once that pause ended.
    fn show_still(&mut self, pause: u64, rgba: &CFData, (width, height): (u32, u32)) {
        if !self.held || pause != self.pause {
            return;
        }
        let (width, height) = (width as usize, height as usize);
        let provider = CGDataProvider::with_cf_data(Some(rgba));
        let space = CGColorSpace::new_device_rgb();
        // SAFETY: CoreGraphics' documented function; the data holds
        // `width` × `height` pixels of four bytes, and no decode array is
        // given.
        let picture = unsafe {
            CGImage::new(
                width,
                height,
                8,
                32,
                width * 4,
                space.as_deref(),
                CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0),
                provider.as_deref(),
                std::ptr::null(),
                false,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
        };
        let Some(picture) = picture else {
            log::error!("nsh-scanner: the held frame's picture was not made");
            return;
        };
        self.picture = Some(picture);
        self.place_still();
        self.still.setHidden(false);
    }

    /// Draws the frame held as the preview shows the camera's frames: turned
    /// upright on the display as it is now, mirrored for the front camera,
    /// covering the view.
    fn place_still(&self) {
        let Some(picture) = &self.picture else {
            return;
        };
        let shown = *self.live.shown();
        let image = UIImage::imageWithCGImage_scale_orientation(
            picture,
            1.0,
            UIImageOrientation(orientation::image_orientation(
                shown.rotation,
                shown.mirrored,
            )),
        );
        self.still.setImage(Some(&image));
    }

    fn hide_still(&mut self) {
        if self.picture.take().is_some() {
            self.still.setHidden(true);
            self.still.setImage(None);
        }
    }

    /// Lights the torch and zooms as the element asks, as far as the open
    /// camera goes, on the session's queue.
    fn apply_controls(&self) {
        let Some(camera) = self.camera.clone() else {
            return;
        };
        let torch = self.torch && self.has_torch;
        let zoom = orientation::zoom_of(self.zoom, self.max_zoom);
        let camera = Sent(camera);
        self.sessions.exec_async(move || {
            let camera = camera;
            let camera = lock(&camera.0);
            let device = &camera.0.device;
            configure_device(device, |device| {
                // SAFETY: AVFoundation's documented properties, set while
                // the device is locked, each where the device takes it.
                unsafe {
                    let mode = if torch {
                        AVCaptureTorchMode::On
                    } else {
                        AVCaptureTorchMode::Off
                    };
                    if device.hasTorch() && device.isTorchModeSupported(mode) {
                        device.setTorchMode(mode);
                    }
                    device.setVideoZoomFactor(zoom);
                }
            });
        });
    }

    /// A tap at `point` of the view: the camera focuses, and meters,
    /// there for [`FOCUS_HOLD_MS`], then on its own again. Nothing while
    /// paused or before the camera shows.
    fn tapped(&self, point: CGPoint) {
        if !self.tap_to_focus || self.held || !self.ready {
            return;
        }
        let Some(camera) = self.camera.clone() else {
            return;
        };
        // SAFETY: AVFoundation's documented method, on the main thread: the
        // point in the device's unrotated picture, the gravity and the
        // mirror undone.
        let target = unsafe { self.preview.captureDevicePointOfInterestForPoint(point) };
        let tap = self.focusing.fetch_add(1, Ordering::AcqRel) + 1;
        let (focusing, sessions) = (self.focusing.clone(), self.sessions.clone());
        let camera = Sent(camera);
        self.sessions.exec_async(move || {
            let camera = camera;
            focus(&lock(&camera.0).0.device, Some(target));
            let later = DispatchTime::NOW.time((FOCUS_HOLD_MS * 1_000_000) as i64);
            let queue = sessions.clone();
            let ended = queue.after(later, move || {
                let camera = camera;
                if focusing.load(Ordering::Acquire) == tap {
                    focus(&lock(&camera.0).0.device, None);
                }
            });
            if let Err(error) = ended {
                log::warn!("nsh-scanner: the tap's focus will not end: {error:?}");
            }
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `f` with `device` locked for configuration; logs a lock refused.
/// The session's queue.
fn configure_device(device: &AVCaptureDevice, f: impl FnOnce(&AVCaptureDevice)) {
    // SAFETY: AVFoundation's documented locking, unlocked after `f`.
    unsafe {
        match device.lockForConfiguration() {
            Ok(()) => {
                f(device);
                device.unlockForConfiguration();
            }
            Err(error) => log::warn!(
                "nsh-scanner: the camera's controls were not set: {}",
                error.localizedDescription()
            ),
        }
    }
}

/// Focuses, and meters, on `target` of the device's picture, or
/// continuously on its middle again with `None`. The session's queue.
fn focus(device: &AVCaptureDevice, target: Option<CGPoint>) {
    let (point, focus, exposure) = match target {
        Some(point) => (
            point,
            AVCaptureFocusMode::AutoFocus,
            AVCaptureExposureMode::AutoExpose,
        ),
        None => (
            CGPoint::new(0.5, 0.5),
            AVCaptureFocusMode::ContinuousAutoFocus,
            AVCaptureExposureMode::ContinuousAutoExposure,
        ),
    };
    configure_device(device, |device| {
        // SAFETY: AVFoundation's documented properties, set while the device
        // is locked, each where the device takes it: the point first, then
        // the mode that uses it.
        unsafe {
            if device.isFocusPointOfInterestSupported() && device.isFocusModeSupported(focus) {
                device.setFocusPointOfInterest(point);
                device.setFocusMode(focus);
            }
            if device.isExposurePointOfInterestSupported()
                && device.isExposureModeSupported(exposure)
            {
                device.setExposurePointOfInterest(point);
                device.setExposureMode(exposure);
            }
        }
    });
}

/// Configures `session` with the camera facing `front` or the back, its
/// frames to `delegate` on `frames`, and starts it. The session's queue.
fn configure(
    session: Retained<AVCaptureSession>,
    delegate: Retained<FrameDelegate>,
    frames: &DispatchQueue,
    front: bool,
) -> Result<Opened, Failure> {
    let side = if front { "front" } else { "back" };
    let position = if front {
        AVCaptureDevicePosition::Front
    } else {
        AVCaptureDevicePosition::Back
    };
    // SAFETY: AVFoundation's documented API, on the session's queue; the
    // configuration is committed before the session starts.
    unsafe {
        let Some(media) = AVMediaTypeVideo else {
            return Err((UNAVAILABLE, "AVFoundation has no video".into()));
        };
        let kind = AVCaptureDeviceTypeBuiltInWideAngleCamera;
        let Some(device) = AVCaptureDevice::defaultDeviceWithDeviceType_mediaType_position(
            kind,
            Some(media),
            position,
        ) else {
            return Err((UNAVAILABLE, format!("this device has no {side} camera")));
        };
        let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
            .map_err(|error| input_failure(&error))?;
        let output = AVCaptureVideoDataOutput::new();
        let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        let key: &CFString = kCVPixelBufferPixelFormatTypeKey;
        // CFString and NSString are the same objects (toll-free bridged).
        let key: &NSString = &*(key as *const CFString).cast::<NSString>();
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[format.as_ref()]);
        output.setVideoSettings(Some(&settings));
        output.setAlwaysDiscardsLateVideoFrames(true);
        output.setSampleBufferDelegate_queue(
            Some(ProtocolObject::from_ref(&*delegate)),
            Some(frames),
        );

        session.beginConfiguration();
        if session.canSetSessionPreset(AVCaptureSessionPreset1280x720) {
            session.setSessionPreset(AVCaptureSessionPreset1280x720);
        }
        if !session.canAddInput(&input) || !session.canAddOutput(&output) {
            session.commitConfiguration();
            return Err((
                FAILED,
                format!("the {side} camera cannot be configured to scan"),
            ));
        }
        session.addInput(&input);
        session.addOutput(&output);
        if let Some(connection) = output.connectionWithMediaType(media) {
            frames_upright(&connection);
        }
        session.commitConfiguration();

        configure_device(&device, |device| {
            if device.isFocusModeSupported(AVCaptureFocusMode::ContinuousAutoFocus) {
                device.setFocusMode(AVCaptureFocusMode::ContinuousAutoFocus);
            }
        });
        session.startRunning();
        if !session.isRunning() {
            return Err((FAILED, format!("the {side} camera did not start")));
        }
        let torch = device.hasTorch() && device.isTorchModeSupported(AVCaptureTorchMode::On);
        let max_zoom = device
            .activeFormat()
            .videoMaxZoomFactor()
            .clamp(1.0, MAX_ZOOM);
        Ok(Opened {
            camera: Camera {
                session,
                device,
                output,
                _delegate: delegate,
            },
            torch,
            max_zoom,
        })
    }
}

/// Has the frames of `connection` come upright as the phone held upright
/// shows them, never mirrored: what the interface turns, and the front
/// camera's mirror, Rust undoes with each frame.
///
/// # Safety
///
/// On the session's queue, while it is configured.
#[allow(deprecated)] // videoRotationAngle is iOS 17's; NSH runs on 15.
unsafe fn frames_upright(connection: &AVCaptureConnection) {
    // SAFETY: AVFoundation's documented properties, each set where the
    // connection takes it.
    unsafe {
        if connection.isVideoOrientationSupported() {
            connection
                .setVideoOrientation(objc2_av_foundation::AVCaptureVideoOrientation::Portrait);
        }
        if connection.isVideoMirroringSupported() {
            connection.setAutomaticallyAdjustsVideoMirroring(false);
            connection.setVideoMirrored(false);
        }
    }
}

/// Stops `camera`'s session and its frames. The session's queue.
fn stop(camera: &Camera) {
    // SAFETY: AVFoundation's documented API, on the session's queue.
    unsafe {
        camera.output.setSampleBufferDelegate_queue(None, None);
        configure_device(&camera.device, |device| {
            if device.hasTorch() && device.isTorchModeSupported(AVCaptureTorchMode::Off) {
                device.setTorchMode(AVCaptureTorchMode::Off);
            }
        });
        camera.session.stopRunning();
    }
}

/// Why the camera's input was not made, as an error code.
fn input_failure(error: &NSError) -> Failure {
    /// `AVErrorApplicationIsNotAuthorizedToUseDevice`.
    const NOT_AUTHORIZED: isize = -11852;
    /// `AVErrorDeviceAlreadyUsedByAnotherSession`, `AVErrorDeviceInUseByAnotherApplication`.
    const IN_USE: [isize; 2] = [-11804, -11815];
    let message = error.localizedDescription().to_string();
    match error.code() {
        NOT_AUTHORIZED => (DENIED, message),
        code if IN_USE.contains(&code) => (BUSY, message),
        _ => (FAILED, message),
    }
}

/// The words of a session's runtime error.
fn runtime_error(notification: &NSNotification) -> String {
    let error = notification.userInfo().and_then(|info| {
        // SAFETY: AVFoundation's documented key.
        let key = unsafe { AVCaptureSessionErrorKey };
        info.objectForKey(key)
    });
    match error.and_then(|error| error.downcast::<NSError>().ok()) {
        Some(error) => error.localizedDescription().to_string(),
        None => "the camera's session stopped with an error".into(),
    }
}

/// The error an interruption of the session is, if it is one: another
/// app's camera, or another app beside this one on an iPad, is `EBUSY`;
/// the system's heat or pressure `EIO`. The app's background is not:
/// the element stops the camera then anyway.
fn interruption(notification: &NSNotification) -> Option<Failure> {
    let reason = notification.userInfo().and_then(|info| {
        // SAFETY: AVFoundation's documented key.
        let key = unsafe { AVCaptureSessionInterruptionReasonKey };
        info.objectForKey(key)
    })?;
    let reason = reason.downcast::<NSNumber>().ok()?.integerValue();
    match AVCaptureSessionInterruptionReason(reason) {
        AVCaptureSessionInterruptionReason::VideoDeviceInUseByAnotherClient => {
            Some((BUSY, "another app took the camera".into()))
        }
        AVCaptureSessionInterruptionReason::VideoDeviceNotAvailableWithMultipleForegroundApps => {
            Some((
                BUSY,
                "the camera is not available while another app shows beside this one".into(),
            ))
        }
        AVCaptureSessionInterruptionReason::VideoDeviceNotAvailableDueToSystemPressure => Some((
            FAILED,
            "the system stopped the camera (heat or power)".into(),
        )),
        _ => None,
    }
}

// --- The view ----------------------------------------------------------------

/// The ivars of [`CameraView`].
struct ViewIvars {
    handle: i64,
}

define_class!(
    /// The element's view: the preview's layer and the frame held, laid out
    /// with it, and the taps that focus.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NshScannerCameraView"]
    #[ivars = ViewIvars]
    struct CameraView;

    impl CameraView {
        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            // SAFETY: UIView's own layout, first.
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            with_state(self.ivars().handle, State::laid_out);
        }

        #[unsafe(method(tapped:))]
        fn tapped(&self, recognizer: &UITapGestureRecognizer) {
            let point = recognizer.locationInView(Some(self));
            with_state(self.ivars().handle, |state| state.tapped(point));
        }
    }
);

impl CameraView {
    fn new(mtm: MainThreadMarker, handle: i64) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars { handle });
        // SAFETY: UIView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: CGRect::default()] }
    }
}

/// An empty view, for an element whose camera could not be made.
struct Empty(Retained<UIView>);

impl NativeComponent for Empty {
    fn view(&self) -> &UIView {
        &self.0
    }

    fn set_prop(&mut self, _name: &str, _value: Option<&JsonValue>) {}
}

// --- The frames ----------------------------------------------------------------

/// The ivars of [`FrameDelegate`].
struct FrameIvars {
    live: Arc<Live>,
    feeder: Feeder,
    /// The start of the camera it reads for.
    start: u64,
    handle: i64,
}

define_class!(
    /// Hands a session's frames to the element's pipeline, on the frames'
    /// queue.
    #[unsafe(super(NSObject))]
    #[name = "NshScannerFrames"]
    #[ivars = FrameIvars]
    struct FrameDelegate;

    unsafe impl NSObjectProtocol for FrameDelegate {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for FrameDelegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn did_output(
            &self,
            _output: &AVCaptureOutput,
            sample: &CMSampleBuffer,
            _connection: &AVCaptureConnection,
        ) {
            let ivars = self.ivars();
            if ivars.live.start.load(Ordering::Acquire) != ivars.start {
                return;
            }
            if ivars.live.note.swap(false, Ordering::AcqRel) {
                let start = ivars.start;
                on_main(ivars.handle, move |state| state.frame_shown(start));
            }
            if ivars.live.paused.load(Ordering::Acquire) {
                return;
            }
            // Never unwinds into AVFoundation.
            if panic::catch_unwind(AssertUnwindSafe(|| self.read(sample))).is_err() {
                frame_failed(&"reading it panicked");
            }
        }
    }
);

impl FrameDelegate {
    fn new(ivars: FrameIvars) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ivars);
        // SAFETY: NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    /// Offers the frame in `sample` to the pipeline: its luminance plane,
    /// and its chroma plane as U and V a byte apart.
    fn read(&self, sample: &CMSampleBuffer) {
        let ivars = self.ivars();
        // SAFETY: CoreMedia's documented function on the buffer AVFoundation
        // hands the delegate.
        let Some(pixels) = (unsafe { sample.image_buffer() }) else {
            return frame_failed(&"the frame has no pixels");
        };
        if CVPixelBufferGetPixelFormatType(&pixels)
            != kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
            || CVPixelBufferGetPlaneCount(&pixels) != 2
        {
            return frame_failed(&"the frame is not 420f");
        }
        // SAFETY: CoreVideo's documented locking, read only, unlocked below.
        if unsafe { CVPixelBufferLockBaseAddress(&pixels, CVPixelBufferLockFlags::ReadOnly) }
            != kCVReturnSuccess
        {
            return frame_failed(&"the frame's pixels were not locked");
        }
        let plane = |n| {
            let base = CVPixelBufferGetBaseAddressOfPlane(&pixels, n).cast::<u8>();
            let row = CVPixelBufferGetBytesPerRowOfPlane(&pixels, n);
            let rows = CVPixelBufferGetHeightOfPlane(&pixels, n);
            let width = CVPixelBufferGetWidthOfPlane(&pixels, n);
            (!base.is_null()).then(|| {
                // SAFETY: a plane of the buffer locked above, `rows` rows of
                // `row` bytes, which nothing writes while it is locked.
                let bytes = unsafe { std::slice::from_raw_parts(base, row * rows) };
                (bytes, row, width, rows)
            })
        };
        if let Some((luma, row_stride, width, height)) = plane(0) {
            let shown = *ivars.live.shown();
            match LumaImage::with_row_stride(luma, width as u32, height as u32, row_stride) {
                Ok(image) => {
                    let chroma = plane(1).and_then(|(chroma, row_stride, ..)| {
                        Chroma::new(
                            chroma,
                            chroma.get(1..)?,
                            row_stride,
                            2,
                            (width as u32, height as u32),
                        )
                    });
                    ivars.feeder.offer(
                        &image.rotated(shown.rotation),
                        chroma,
                        shown.view,
                        shown.mirrored,
                    );
                }
                Err(error) => frame_failed(&error),
            }
        } else {
            frame_failed(&"the frame has no luminance");
        }
        // SAFETY: the lock taken above.
        unsafe { CVPixelBufferUnlockBaseAddress(&pixels, CVPixelBufferLockFlags::ReadOnly) };
    }
}

// --- The permission and the Scanner module -----------------------------------

/// Whether the app's Info.plist says why it uses the camera, without which
/// the system ends an app that asks.
fn described() -> bool {
    NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str(USAGE_DESCRIPTION))
        .is_some()
}

/// The camera's permission, as AVFoundation tells it.
fn authorization() -> Option<AVAuthorizationStatus> {
    // SAFETY: AVFoundation's documented constant and class method, safe
    // from any thread.
    unsafe {
        let media = AVMediaTypeVideo?;
        Some(AVCaptureDevice::authorizationStatusForMediaType(media))
    }
}

/// Whether the app may open the camera now.
fn authorized() -> bool {
    described() && authorization() == Some(AVAuthorizationStatus::Authorized)
}

/// Asks the user for the camera with the system's prompt; `answered`
/// hears whether the user allowed it, on a queue of AVFoundation's.
fn ask(answered: impl Fn(bool) + 'static) {
    let handler = RcBlock::new(move |granted: Bool| answered(granted.as_bool()));
    // SAFETY: AVFoundation's documented constant and class method; the
    // app's Info.plist describes the camera's use (checked by the callers).
    unsafe {
        match AVMediaTypeVideo {
            Some(media) => {
                AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &handler)
            }
            None => handler.call((Bool::NO,)),
        }
    }
}

/// Whether there is a camera to scan with: on iPhones and iPads; not in
/// the simulator, which has none, nor on Mac Catalyst, whose development
/// host NSH does not entitle to the camera.
pub(crate) fn available() -> bool {
    if cfg!(target_abi = "macabi") {
        return false;
    }
    // SAFETY: AVFoundation's documented constant and class method, safe
    // from any thread.
    unsafe {
        AVMediaTypeVideo
            .is_some_and(|media| AVCaptureDevice::defaultDeviceWithMediaType(media).is_some())
    }
}

pub(crate) fn access() -> CameraAccess {
    if !available() {
        return CameraAccess::Unavailable;
    }
    if !described() {
        log::error!("nsh-scanner: the app's Info.plist has no {USAGE_DESCRIPTION}");
        return CameraAccess::Undeclared;
    }
    match authorization() {
        Some(AVAuthorizationStatus::Authorized) => CameraAccess::Granted,
        Some(AVAuthorizationStatus::NotDetermined) => CameraAccess::NotDetermined,
        // Restricted (parental controls, a device policy) is not the user's
        // to change either, but the system's settings are where it shows.
        Some(_) => CameraAccess::Denied,
        None => CameraAccess::Unavailable,
    }
}

pub(crate) async fn request_access() -> CameraAccess {
    let now = access();
    if now != CameraAccess::NotDetermined {
        return now;
    }
    let answer: Arc<Mutex<(bool, Option<Waker>)>> = Arc::default();
    let told = answer.clone();
    ask(move |_| {
        let mut answer = lock(&told);
        answer.0 = true;
        if let Some(waker) = answer.1.take() {
            waker.wake();
        }
    });
    poll_fn(|cx| {
        let mut answer = lock(&answer);
        if answer.0 {
            Poll::Ready(())
        } else {
            answer.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await;
    access()
}
