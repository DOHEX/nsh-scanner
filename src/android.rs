//! The scanner on Android.
//!
//! The camera is the crate's Java library (`android/java`, packaged as
//! `android/nsh-scanner.jar` through `[package.metadata.nsh.android]`):
//! `nsh.scanner.ScannerCamera`, one per element, shows the back camera's
//! preview in a `TextureView` and hands each frame's luminance plane to
//! [`frame`], a native method this module registers on the class, which
//! offers it to the element's [`Pipeline`]. Codes and errors reach the
//! element as its native events (`scan`, `error`); the camera's
//! permission is asked through NSH's prompts ([`permissions`]) when the
//! element first runs the camera.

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
};

use nsh::{
    ComponentContext, Components, NativeComponent,
    jni::{
        JNIEnv, NativeMethod,
        objects::{GlobalRef, JByteBuffer, JClass, JObject, JString, JValue},
        sys::{jfloat, jint, jlong, jobject},
    },
    permissions::{self, Permission, PermissionError},
    proxy::{self, Proxy},
};
use nsh_core::JsonValue;

use crate::{
    image::{LumaImage, Rotation},
    module::CameraAccess,
    pipeline::{Config, Feeder, Pipeline},
    view::VIEW_COMPONENT,
    wire,
};

/// The camera's Java class, by binary name.
const CLASS: &str = "nsh.scanner.ScannerCamera";
const CAMERA: &str = "android.permission.CAMERA";

/// The pipeline of each element, by the handle its camera passes with
/// every frame: an element's frames find nothing once it is gone.
static FEEDERS: LazyLock<Mutex<HashMap<i64, Feeder>>> = LazyLock::new(Mutex::default);
static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

fn feeders() -> MutexGuard<'static, HashMap<i64, Feeder>> {
    FEEDERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Registers the scanner's view on `components`.
pub(crate) fn register(components: &Components) {
    components.register(
        VIEW_COMPONENT,
        Rc::new(|context: ComponentContext| -> Box<dyn NativeComponent> {
            match context.with_env(|env| Scanner::new(env, &context)) {
                Ok(scanner) => Box::new(scanner),
                Err(error) => {
                    log::error!(
                        "nsh-scanner: the camera's view could not be made ({error}); is the crate's Java \
                         library packaged?"
                    );
                    context.emit(
                        "error",
                        wire::error_json("EIO", "the camera's view could not be made"),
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
    fn new(env: &mut JNIEnv<'_>, context: &ComponentContext) -> nsh::jni::errors::Result<Self> {
        let class = class(env, context)?;
        // The frames' way into Rust: registered on the class the app's
        // loader loaded, again for each element (harmless, and right after
        // a development host loaded the class anew).
        env.register_native_methods(
            &class,
            &[NativeMethod {
                name: "frame".into(),
                sig: "(JLjava/nio/ByteBuffer;IIIIFF)V".into(),
                fn_ptr: frame as *mut c_void,
            }],
        )?;
        let tell = Attached(Some(context.clone()));
        let pipeline = Pipeline::start(move |codes| {
            if let Some(context) = &tell.0 {
                context.emit("scan", wire::scan_json(&codes));
            }
        });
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
        feeders().insert(handle, pipeline.feeder());
        Ok(Self {
            camera: env.new_global_ref(camera)?,
            view: env.new_global_ref(view)?,
            _listener: listener,
            handle,
            pipeline,
            config: Config::default(),
            context: context.clone(),
            running: false,
            starts: Arc::default(),
        })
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
                    wire::error_json("EACCES", "the app does not declare the camera's permission"),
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
            "formats" => {
                self.config.formats = wire::formats_of(value);
                self.pipeline.configure(self.config.clone());
            }
            "scanArea" => {
                self.config.scan_area = wire::region_of(value);
                self.pipeline.configure(self.config.clone());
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

/// `ScannerCamera.frame`: a frame's luminance plane, which Java closes
/// once this returns. Never unwinds into Java.
extern "system" fn frame(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    luma: JByteBuffer<'_>,
    width: jint,
    height: jint,
    row_stride: jint,
    rotation: jint,
    view_width: jfloat,
    view_height: jfloat,
) {
    let read = panic::catch_unwind(AssertUnwindSafe(|| {
        let Some(feeder) = feeders().get(&handle).cloned() else {
            return;
        };
        let (Ok(address), Ok(len)) = (
            env.get_direct_buffer_address(&luma),
            env.get_direct_buffer_capacity(&luma),
        ) else {
            return;
        };
        let (Ok(width), Ok(height), Ok(row_stride)) = (
            u32::try_from(width),
            u32::try_from(height),
            usize::try_from(row_stride),
        ) else {
            return;
        };
        // SAFETY: the plane of an `Image` Java holds open until this
        // returns; nothing writes it meanwhile.
        let data = unsafe { std::slice::from_raw_parts(address, len) };
        match LumaImage::with_row_stride(data, width, height, row_stride) {
            Ok(image) => {
                feeder.offer(
                    &image.rotated(rotation_of(rotation)),
                    (view_width, view_height),
                );
            }
            Err(error) => log::warn!("nsh-scanner: a frame was not read: {error}"),
        }
    }));
    if read.is_err() {
        log::error!("nsh-scanner: reading a frame panicked");
    }
}

/// The turn of `degrees` clockwise.
fn rotation_of(degrees: jint) -> Rotation {
    match degrees.rem_euclid(360) {
        90 => Rotation::Clockwise90,
        180 => Rotation::Clockwise180,
        270 => Rotation::Clockwise270,
        _ => Rotation::Upright,
    }
}

/// An element's context held by a thread of the crate's own (the
/// decoding thread): its JNI reference goes with the thread attached to
/// the VM, as JNI wants.
struct Attached(Option<ComponentContext>);

impl Drop for Attached {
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
        wire::error_json("EACCES", "the user does not let the app use the camera"),
    );
}

fn permission_failed(context: &ComponentContext, error: &PermissionError) {
    log::error!("nsh-scanner: the camera's permission was not asked: {error}");
    context.emit(
        "error",
        wire::error_json(
            "EIO",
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
        Err(error) => {
            log::error!("nsh-scanner: the camera's permission was not read: {error}");
            CameraAccess::Unavailable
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
            CameraAccess::Unavailable
        }
        _ => CameraAccess::Unavailable,
    }
}
