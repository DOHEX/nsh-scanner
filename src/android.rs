//! The scanner on Android.
//!
//! The camera is the crate's Java library (`android/java`, packaged as
//! `android/nsh-scanner.jar` through `[package.metadata.nsh.android]`):
//! `nsh.scanner.ScannerCamera`, one per element, shows the back or front
//! camera's preview in a `TextureView` and hands each frame's planes to [`frame`],
//! a native method this module registers on the class, which offers them
//! to the element's [`Pipeline`], and tells it how the view shows them
//! ([`view_changed`]); the picture of the frame a pause holds goes back to
//! the camera to show over its preview ([`show_still`]). Codes and errors
//! reach the element as its native events (`scan`, `paused`,
//! `pausedLayout`, `error`); the camera's permission is asked through NSH's
//! prompts ([`permissions`]) when the element first runs the camera.

use std::{
    collections::HashMap,
    ffi::c_void,
    future::Future,
    panic::{self, AssertUnwindSafe},
    rc::Rc,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicI64, AtomicU64, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    time::Instant,
};

use nsh::{
    ComponentContext, Components, NativeComponent,
    jni::{
        JNIEnv, NativeMethod,
        objects::{GlobalRef, JByteBuffer, JClass, JObject, JString, JValue},
        sys::{jboolean, jfloat, jint, jlong, jobject},
    },
    permissions::{self, Permission, PermissionError},
    proxy::{self, Proxy},
};
use nsh_core::JsonValue;

use crate::{
    facing::CameraFacing,
    image::{LumaImage, Rotation},
    module::CameraAccess,
    picture::Chroma,
    pipeline::{Config, Feeder, Pipeline, Report},
    throttle::{self, Throttle},
    view::{DENIED, FAILED, UNDECLARED, VIEW_COMPONENT},
    wire,
};

/// The camera's Java class, by binary name.
const CLASS: &str = "nsh.scanner.ScannerCamera";
const CAMERA: &str = "android.permission.CAMERA";

/// The pipeline of each element, by the handle its camera passes with
/// every frame: an element's frames find nothing once it is gone.
static FEEDERS: LazyLock<Mutex<HashMap<i64, Feeder>>> = LazyLock::new(Mutex::default);
static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// The log of frames that were not read: a camera that fails does so on
/// every frame, 30 times a second.
static FRAME_FAILURES: Throttle = Throttle::new(throttle::EVERY);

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

fn feeders() -> MutexGuard<'static, HashMap<i64, Feeder>> {
    FEEDERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Registers the scanner's view on `components`.
pub(crate) fn register(components: &Components) {
    components.register(
        VIEW_COMPONENT,
        Rc::new(|context: ComponentContext| -> Box<dyn NativeComponent> {
            match context.with_env(|env| Scanner::new(env, &context)) {
                Ok(Ok(scanner)) => Box::new(scanner),
                // No decoding thread: the camera has nothing to read its
                // frames, so the view reports it rather than the app
                // ending.
                Ok(Err(error)) => {
                    log::error!("nsh-scanner: the decoding thread did not start: {error}");
                    context.emit(
                        "error",
                        wire::error_json(
                            FAILED,
                            &format!("the scanner's decoding thread did not start: {error}"),
                        ),
                    );
                    Box::new(Empty::new(&context))
                }
                Err(error) => {
                    log::error!(
                        "nsh-scanner: the camera's view could not be made ({error}); is the crate's Java \
                         library packaged?"
                    );
                    context.emit(
                        "error",
                        wire::error_json(FAILED, "the camera's view could not be made"),
                    );
                    Box::new(Empty::new(&context))
                }
            }
        }),
    );
}

/// An element's camera.
struct Scanner {
    camera: GlobalRef,
    view: GlobalRef,
    /// What the camera tells the element through; dropped with it.
    _listener: Proxy,
    handle: i64,
    pipeline: Pipeline,
    config: Config,
    context: ComponentContext,
    running: bool,
    /// Changes with each start and stop: a permission answered after a
    /// stop starts nothing.
    starts: Arc<AtomicU64>,
}

impl Scanner {
    /// The element's camera; the inner error when the system made no
    /// decoding thread (the outer one is JNI's, whose exception
    /// [`ComponentContext::with_env`] clears).
    fn new(
        env: &mut JNIEnv<'_>,
        context: &ComponentContext,
    ) -> nsh::jni::errors::Result<std::io::Result<Self>> {
        let class = class(env, context)?;
        // The frames' way into Rust: registered on the class the app's
        // loader loaded, again for each element (harmless, and right after
        // a development host loaded the class anew).
        env.register_native_methods(
            &class,
            &[
                NativeMethod {
                    name: "frame".into(),
                    sig: "(JLjava/nio/ByteBuffer;Ljava/nio/ByteBuffer;Ljava/nio/ByteBuffer;IIIIIIFFZ)V"
                        .into(),
                    fn_ptr: frame as *mut c_void,
                },
                NativeMethod {
                    name: "viewChanged".into(),
                    sig: "(JIFF)V".into(),
                    fn_ptr: view_changed as *mut c_void,
                },
            ],
        )?;
        let told = context.clone();
        let listener = proxy::implement(
            env,
            &["java.util.function.BiConsumer"],
            move |env, method, args| {
                if method == "accept" {
                    let name = env.get_object_array_element(args, 0)?;
                    let name = string(env, name)?;
                    let json = env.get_object_array_element(args, 1)?;
                    let json = string(env, json)?;
                    told.emit(
                        &name,
                        serde_json::from_str(&json).unwrap_or(JsonValue::Null),
                    );
                }
                Ok(None)
            },
        )?;
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        let camera = env.new_object(
            &class,
            "(Landroid/content/Context;Ljava/util/function/BiConsumer;J)V",
            &[
                JValue::Object(context.android_context().as_obj()),
                JValue::Object(listener.as_obj()),
                JValue::Long(handle),
            ],
        )?;
        let view = env
            .call_method(&camera, "view", "()Landroid/view/View;", &[])?
            .l()?;
        let camera = env.new_global_ref(camera)?;
        let tell = Attached(Some((context.clone(), camera.clone())));
        let started = Pipeline::start(move |report| {
            let Some((context, camera)) = &tell.0 else {
                return;
            };
            match report {
                Report::Scan(codes) => context.emit("scan", wire::scan_json(&codes)),
                Report::Still {
                    pause,
                    rgba,
                    width,
                    height,
                } => show_still(camera, pause, rgba, (width, height)),
                Report::Held(codes) => context.emit("paused", wire::scan_json(&codes)),
                Report::HeldLayout(codes) => {
                    context.emit("pausedLayout", wire::scan_json(&codes));
                }
            }
        });
        let pipeline = match started {
            Ok(pipeline) => pipeline,
            Err(error) => {
                // The camera's own thread runs from its construction.
                env.call_method(&camera, "destroy", "()V", &[])?;
                return Ok(Err(error));
            }
        };
        feeders().insert(handle, pipeline.feeder());
        Ok(Ok(Self {
            camera,
            view: env.new_global_ref(view)?,
            _listener: listener,
            handle,
            pipeline,
            config: Config::default(),
            context: context.clone(),
            running: false,
            starts: Arc::default(),
        }))
    }

    /// Runs the camera: at once when the app may use it, after the user
    /// answers the system's prompt when it can ask, and not at all when
    /// the user refused (`EACCES`).
    fn start(&mut self, env: &mut JNIEnv<'_>) {
        let start = self.starts.fetch_add(1, Ordering::AcqRel) + 1;
        self.pipeline.reset();
        self.set_running(env, true);
        match permissions::state(CAMERA) {
            Ok(Permission::Granted) => {}
            Ok(Permission::Default) => {
                let asking = permissions::request(&[CAMERA]);
                let (camera, starts, context) = (
                    self.camera.clone(),
                    self.starts.clone(),
                    self.context.clone(),
                );
                // The prompt answers later: waited for off the UI thread,
                // attached to the VM, where the references it holds go.
                std::thread::spawn(move || {
                    let _ = nsh::with_env(|_| Ok(()));
                    let answer = block_on(asking);
                    if starts.load(Ordering::Acquire) != start {
                        return;
                    }
                    match answer {
                        Ok(states) if states.first() == Some(&Permission::Granted) => {
                            let told = nsh::with_env(|env| {
                                env.call_method(&camera, "permissionAnswered", "()V", &[])
                                    .map(drop)
                            });
                            if let Err(error) = told {
                                log::error!(
                                    "nsh-scanner: the camera was not told it may open: {error}"
                                );
                            }
                        }
                        Ok(_) => refused(&context),
                        Err(error) => permission_failed(&context, &error),
                    }
                });
            }
            Ok(Permission::Undeclared) => {
                log::error!(
                    "nsh-scanner: the app's manifest does not declare {CAMERA}; nsh declares it from the \
                     crate's metadata when it builds the app"
                );
                self.context.emit(
                    "error",
                    wire::error_json(
                        UNDECLARED,
                        "the app does not declare the camera's permission",
                    ),
                );
            }
            Ok(_) => refused(&self.context),
            Err(error) => permission_failed(&self.context, &error),
        }
    }

    fn stop(&mut self, env: &mut JNIEnv<'_>) {
        self.starts.fetch_add(1, Ordering::AcqRel);
        self.pipeline.reset();
        self.set_running(env, false);
    }

    /// Hands the camera one of the element's controls, `what` for the log.
    fn tell(
        &self,
        env: &mut JNIEnv<'_>,
        method: &str,
        sig: &str,
        value: JValue<'_, '_>,
        what: &str,
    ) {
        if let Err(error) = env.call_method(&self.camera, method, sig, &[value]) {
            log::error!("nsh-scanner: the camera's {what} was not set: {error}");
        }
    }

    fn set_running(&self, env: &mut JNIEnv<'_>, on: bool) {
        if let Err(error) = env.call_method(
            &self.camera,
            "setRunning",
            "(Z)V",
            &[JValue::Bool(on.into())],
        ) {
            log::error!(
                "nsh-scanner: the camera was not {}: {error}",
                if on { "started" } else { "stopped" }
            );
        }
    }
}

impl NativeComponent for Scanner {
    fn view(&self) -> &GlobalRef {
        &self.view
    }

    fn set_prop(&mut self, env: &mut JNIEnv<'_>, name: &str, value: Option<&JsonValue>) {
        match name {
            "running" => {
                let on = value.and_then(JsonValue::as_bool).unwrap_or(false);
                if on != self.running {
                    self.running = on;
                    if on {
                        self.start(env);
                    } else {
                        self.stop(env);
                    }
                }
            }
            "paused" => {
                let paused = value.and_then(JsonValue::as_bool).unwrap_or(false);
                let pause = self.pipeline.pause(paused);
                if let Err(error) = env.call_method(
                    &self.camera,
                    "setPaused",
                    "(ZJ)V",
                    &[JValue::Bool(paused.into()), JValue::Long(pause as jlong)],
                ) {
                    log::error!("nsh-scanner: the camera was not paused or resumed: {error}");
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
                let on = value.and_then(JsonValue::as_bool).unwrap_or(false);
                self.tell(env, "setTorch", "(Z)V", JValue::Bool(on.into()), "torch");
            }
            "zoom" => {
                let ratio = value.and_then(JsonValue::as_f64).unwrap_or(1.0) as f32;
                self.tell(env, "setZoom", "(F)V", JValue::Float(ratio), "zoom");
            }
            "facing" => {
                let front = wire::facing_of(value) == CameraFacing::Front;
                self.tell(
                    env,
                    "setFacing",
                    "(Z)V",
                    JValue::Bool(front.into()),
                    "facing",
                );
            }
            "tapToFocus" => {
                let on = value.and_then(JsonValue::as_bool).unwrap_or(true);
                self.tell(
                    env,
                    "setTapToFocus",
                    "(Z)V",
                    JValue::Bool(on.into()),
                    "tap to focus",
                );
            }
            _ => {}
        }
    }

    fn destroy(&mut self, env: &mut JNIEnv<'_>) {
        feeders().remove(&self.handle);
        self.starts.fetch_add(1, Ordering::AcqRel);
        if let Err(error) = env.call_method(&self.camera, "destroy", "()V", &[]) {
            log::error!("nsh-scanner: the camera was not closed: {error}");
        }
    }
}

/// `ScannerCamera.frame`: a frame's planes, which Java closes once this
/// returns: its luminance (`luma`, rows `row_stride` bytes apart) and
/// chroma (`u` and `v`, samples `chroma_pixel_stride` bytes apart in rows
/// `chroma_row_stride` apart); the view shows it left for right if
/// `mirrored`. Never unwinds into Java.
extern "system" fn frame(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    luma: JByteBuffer<'_>,
    u: JByteBuffer<'_>,
    v: JByteBuffer<'_>,
    width: jint,
    height: jint,
    row_stride: jint,
    chroma_row_stride: jint,
    chroma_pixel_stride: jint,
    rotation: jint,
    view_width: jfloat,
    view_height: jfloat,
    mirrored: jboolean,
) {
    let read = panic::catch_unwind(AssertUnwindSafe(|| {
        let Some(feeder) = feeders().get(&handle).cloned() else {
            return;
        };
        let (Ok(width), Ok(height), Ok(row_stride)) = (
            u32::try_from(width),
            u32::try_from(height),
            usize::try_from(row_stride),
        ) else {
            return;
        };
        // SAFETY: the planes of an `Image` Java holds open until this
        // returns; nothing writes them meanwhile.
        let (luma, u, v) = unsafe { (bytes(&env, &luma), bytes(&env, &u), bytes(&env, &v)) };
        let Some(luma) = luma else {
            return;
        };
        match LumaImage::with_row_stride(luma, width, height, row_stride) {
            Ok(image) => {
                let chroma = match (
                    u,
                    v,
                    usize::try_from(chroma_row_stride),
                    usize::try_from(chroma_pixel_stride),
                ) {
                    (Some(u), Some(v), Ok(row_stride), Ok(pixel_stride)) => {
                        Chroma::new(u, v, row_stride, pixel_stride, (width, height))
                    }
                    _ => None,
                };
                feeder.offer(
                    &image.rotated(Rotation::clockwise(rotation)),
                    chroma,
                    (view_width, view_height),
                    mirrored != 0,
                );
            }
            Err(error) => frame_failed(&error),
        }
    }));
    if read.is_err() {
        frame_failed(&"reading it panicked");
    }
}

/// `ScannerCamera.viewChanged`: the view shows the camera's frames turned
/// `rotation` degrees clockwise to stand upright, `view_width` ×
/// `view_height` points large. Never unwinds into Java.
extern "system" fn view_changed(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    rotation: jint,
    view_width: jfloat,
    view_height: jfloat,
) {
    let told = panic::catch_unwind(|| {
        if let Some(feeder) = feeders().get(&handle).cloned() {
            feeder.view_changed(Rotation::clockwise(rotation), (view_width, view_height));
        }
    });
    if told.is_err() {
        log::error!("nsh-scanner: telling how the view shows frames panicked");
    }
}

/// The bytes of a direct buffer.
///
/// # Safety
///
/// Nothing may write or free the buffer's memory while the bytes are
/// read.
unsafe fn bytes<'a>(env: &JNIEnv<'_>, buffer: &JByteBuffer<'_>) -> Option<&'a [u8]> {
    let address = env.get_direct_buffer_address(buffer).ok()?;
    let len = env.get_direct_buffer_capacity(buffer).ok()?;
    // SAFETY: the buffer's memory, `len` bytes from `address`, which the
    // caller keeps as it is.
    Some(unsafe { std::slice::from_raw_parts(address, len) })
}

/// Hands the camera the picture of the frame pause `pause` holds, to show
/// over its preview: `size` pixels as the camera stores them, four bytes
/// of RGBA each. On the decoding thread.
fn show_still(camera: &GlobalRef, pause: u64, rgba: &[u8], (width, height): (u32, u32)) {
    let shown = nsh::with_env(|env| {
        // SAFETY: `showHeld` only reads the buffer, copies it before it
        // returns, and keeps no reference to it; `rgba` outlives the call.
        let pixels = unsafe { env.new_direct_byte_buffer(rgba.as_ptr().cast_mut(), rgba.len()) }?;
        env.call_method(
            camera,
            "showHeld",
            "(JLjava/nio/ByteBuffer;II)V",
            &[
                JValue::Long(pause as jlong),
                JValue::Object(&pixels),
                JValue::Int(width as jint),
                JValue::Int(height as jint),
            ],
        )
        .map(drop)
    });
    if let Err(error) = shown {
        log::error!("nsh-scanner: the held frame was not shown: {error}");
    }
}

/// An element's references held by a thread of the crate's own (the
/// decoding thread): they go with the thread attached to the VM, as JNI
/// wants.
struct Attached<T>(Option<T>);

impl<T> Drop for Attached<T> {
    fn drop(&mut self) {
        let context = self.0.take();
        let _ = nsh::with_env(move |_| {
            drop(context);
            Ok(())
        });
    }
}

/// The camera's class, by the class loader of the view's context, the
/// app's, which loads the crate's Java library from the package: JNI's
/// `FindClass` would take the loader of whatever called into Rust.
fn class<'local>(
    env: &mut JNIEnv<'local>,
    context: &ComponentContext,
) -> nsh::jni::errors::Result<JClass<'local>> {
    let loader = env
        .call_method(
            context.android_context(),
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )?
        .l()?;
    let name = env.new_string(CLASS)?;
    let class = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?;
    Ok(JClass::from(class))
}

/// A Java string as Rust's (`""` for null).
fn string(env: &mut JNIEnv<'_>, object: JObject<'_>) -> nsh::jni::errors::Result<String> {
    if object.is_null() {
        return Ok(String::new());
    }
    Ok(env.get_string(&JString::from(object))?.into())
}

fn refused(context: &ComponentContext) {
    log::info!("nsh-scanner: the user does not let the app use the camera");
    context.emit(
        "error",
        wire::error_json(DENIED, "the user does not let the app use the camera"),
    );
}

fn permission_failed(context: &ComponentContext, error: &PermissionError) {
    log::error!("nsh-scanner: the camera's permission was not asked: {error}");
    context.emit(
        "error",
        wire::error_json(
            FAILED,
            &format!("the camera's permission was not asked: {error}"),
        ),
    );
}

/// Runs `future` to its end on this thread: the permission prompt's
/// answer, on a thread of its own.
fn block_on<T>(future: impl Future<Output = T>) -> T {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::park();
    }
}

/// An empty view, for an element whose camera could not be made.
struct Empty {
    view: GlobalRef,
}

impl Empty {
    fn new(context: &ComponentContext) -> Self {
        let view = context
            .with_env(|env| {
                let view = env.new_object(
                    "android/view/View",
                    "(Landroid/content/Context;)V",
                    &[JValue::Object(context.android_context().as_obj())],
                )?;
                env.new_global_ref(view)
            })
            // The element needs a view; one the framework cannot make
            // leaves nothing to show.
            .expect("nsh-scanner: an android.view.View");
        Self { view }
    }
}

impl NativeComponent for Empty {
    fn view(&self) -> &GlobalRef {
        &self.view
    }

    fn set_prop(&mut self, _env: &mut JNIEnv<'_>, _name: &str, _value: Option<&JsonValue>) {}
}

// --- The Scanner module ------------------------------------------------------

/// Whether the device has a camera (`android.hardware.camera.any`).
pub(crate) fn available() -> bool {
    let context = ndk_context::android_context().context() as jobject;
    nsh::with_env(|env| {
        // SAFETY: the app's Context, a global reference NSH keeps for the
        // process's life (ndk-context); borrowed, not deleted.
        let context = unsafe { JObject::from_raw(context) };
        let packages = env
            .call_method(
                &context,
                "getPackageManager",
                "()Landroid/content/pm/PackageManager;",
                &[],
            )?
            .l()?;
        let feature = env.new_string("android.hardware.camera.any")?;
        env.call_method(
            &packages,
            "hasSystemFeature",
            "(Ljava/lang/String;)Z",
            &[JValue::Object(&feature)],
        )?
        .z()
    })
    .unwrap_or(false)
}

pub(crate) fn access() -> CameraAccess {
    if !available() {
        return CameraAccess::Unavailable;
    }
    match permissions::state(CAMERA) {
        Ok(state) => access_of(state),
        // There is a camera: the app may still ask for it, and asking
        // tells what the user allows.
        Err(error) => {
            log::error!("nsh-scanner: the camera's permission was not read: {error}");
            CameraAccess::NotDetermined
        }
    }
}

pub(crate) async fn request_access() -> CameraAccess {
    if !available() {
        return CameraAccess::Unavailable;
    }
    match permissions::request(&[CAMERA]).await {
        Ok(states) => states
            .first()
            .copied()
            .map_or(CameraAccess::Unavailable, access_of),
        Err(error) => {
            log::error!("nsh-scanner: the camera's permission was not asked: {error}");
            access()
        }
    }
}

fn access_of(state: Permission) -> CameraAccess {
    match state {
        Permission::Granted => CameraAccess::Granted,
        Permission::Default => CameraAccess::NotDetermined,
        Permission::Denied => CameraAccess::Denied,
        Permission::Undeclared => {
            log::error!("nsh-scanner: the app's manifest does not declare {CAMERA}");
            CameraAccess::Undeclared
        }
        _ => CameraAccess::Unavailable,
    }
}
