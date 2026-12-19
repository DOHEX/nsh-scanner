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

const MAX_ZOOM: f64 = 10.0;

const FOCUS_HOLD_MS: u64 = 4000;

const USAGE_DESCRIPTION: &str = "NSCameraUsageDescription";

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

static FRAME_FAILURES: Throttle = Throttle::new(throttle::EVERY);

thread_local! {
    static SCANNERS: RefCell<HashMap<i64, Weak<RefCell<State>>>> = RefCell::default();
}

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

fn with_state(handle: i64, f: impl FnOnce(&mut State)) {
    let Some(state) = SCANNERS.with_borrow(|all| all.get(&handle).and_then(Weak::upgrade)) else {
        return;
    };
    match state.try_borrow_mut() {
        Ok(mut state) => f(&mut state),
        Err(_) => log::warn!("nsh-scanner: the camera's state was in use; a callback was left"),
    }
}

fn on_main(handle: i64, f: impl FnOnce(&mut State) + Send + 'static) {
    DispatchQueue::main().exec_async(move || with_state(handle, f));
}

struct Sent<T>(T);

// SAFETY: AVFoundation's sessions and devices are safe to use from another
// thread, one at a time, as Apple's samples do; only the session's serial
// queue and the main thread touch them, never at once for the same
// configuration.
unsafe impl<T> Send for Sent<T> {}

pub(crate) fn register(components: &Components) {
    components.register(
        VIEW_COMPONENT,
        Rc::new(|context: ComponentContext| -> Box<dyn NativeComponent> {
            let mtm = MainThreadMarker::new()
                .expect("nsh-scanner: components are made on the main thread");
            match Scanner::new(mtm, &context) {
                Ok(scanner) => Box::new(scanner),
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

#[derive(Debug, Clone, Copy)]
struct Shown {
    rotation: Rotation,
    view: (f32, f32),
    mirrored: bool,
}

struct Live {
    start: AtomicU64,
    shown: Mutex<Shown>,
    paused: AtomicBool,
    note: AtomicBool,
}

impl Live {
    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Camera {
    session: Retained<AVCaptureSession>,
    device: Retained<AVCaptureDevice>,
    output: Retained<AVCaptureVideoDataOutput>,
    _delegate: Retained<FrameDelegate>,
}

struct Opened {
    camera: Camera,
    torch: bool,
    max_zoom: f64,
}

type Failure = (&'static str, String);

struct State {
    handle: i64,
    mtm: MainThreadMarker,
    context: ComponentContext,
    view: Retained<CameraView>,
    preview: Retained<AVCaptureVideoPreviewLayer>,
    still: Retained<UIImageView>,
    picture: Option<CFRetained<CGImage>>,
    pipeline: Pipeline,
    config: Config,
    live: Arc<Live>,
    sessions: DispatchRetained<DispatchQueue>,
    frames: DispatchRetained<DispatchQueue>,
    session: Option<Retained<AVCaptureSession>>,
    camera: Option<Arc<Mutex<Sent<Camera>>>>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    orientations: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,

    running: bool,
    runs: u64,
    failed: bool,
    open: bool,
    starts: u64,
    ready: bool,
    held: bool,
    pause: u64,
    front: bool,
    torch: bool,
    zoom: f64,
    tap_to_focus: bool,
    has_torch: bool,
    max_zoom: f64,
    focusing: Arc<AtomicU64>,
}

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

    fn fail(&mut self, code: &'static str, message: String) {
        if code == FAILED {
            log::error!("nsh-scanner: the camera failed: {message}");
        }
        self.failed = true;
        self.update();
        self.context.emit("error", wire::error_json(code, &message));
    }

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

    fn opened(&mut self, start: u64, opened: Result<Sent<Opened>, Failure>) {
        if start != self.starts {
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

    fn watch_orientation(&mut self) {
        UIDevice::currentDevice(self.mtm).beginGeneratingDeviceOrientationNotifications();
        let handle = self.handle;
        let turned = RcBlock::new(move |_: NonNull<NSNotification>| {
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
                    #[allow(deprecated)]
                    scene.interfaceOrientation()
                })
                .0,
        );
        // SAFETY: AVFoundation's documented properties, on the main thread;
        // the orientation is set only where the connection takes it.
        #[allow(deprecated)]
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

    fn frame_shown(&mut self, start: u64) {
        if start != self.starts || self.camera.is_none() || self.held {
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
        // SAFETY: CFString and NSString are the same objects (toll-free bridged).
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

/// # Safety
///
/// On the session's queue, while it is configured.
#[allow(deprecated)]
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

fn input_failure(error: &NSError) -> Failure {
    const NOT_AUTHORIZED: isize = -11852;
    const IN_USE: [isize; 2] = [-11804, -11815];
    let message = error.localizedDescription().to_string();
    match error.code() {
        NOT_AUTHORIZED => (DENIED, message),
        code if IN_USE.contains(&code) => (BUSY, message),
        _ => (FAILED, message),
    }
}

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

struct ViewIvars {
    handle: i64,
}

define_class!(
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

struct Empty(Retained<UIView>);

impl NativeComponent for Empty {
    fn view(&self) -> &UIView {
        &self.0
    }

    fn set_prop(&mut self, _name: &str, _value: Option<&JsonValue>) {}
}

struct FrameIvars {
    live: Arc<Live>,
    feeder: Feeder,
    start: u64,
    handle: i64,
}

define_class!(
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

fn described() -> bool {
    NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str(USAGE_DESCRIPTION))
        .is_some()
}

fn authorization() -> Option<AVAuthorizationStatus> {
    // SAFETY: AVFoundation's documented constant and class method, safe
    // from any thread.
    unsafe {
        let media = AVMediaTypeVideo?;
        Some(AVCaptureDevice::authorizationStatusForMediaType(media))
    }
}

fn authorized() -> bool {
    described() && authorization() == Some(AVAuthorizationStatus::Authorized)
}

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
