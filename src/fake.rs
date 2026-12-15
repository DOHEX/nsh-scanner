//! The camera of headless runs (`nsh test`): the fake
//! `"nsh-scanner/camera"` ([`nsh_core::fake`]), which the headless driver
//! installs before the app starts. A [`ScannerView`](crate::ScannerView)
//! then runs on it wherever the test runs, as on a device whose user let
//! the app use the camera, and [`Scanner`](crate::Scanner) answers from
//! it. A test calls it by name (TS `app.fake("nsh-scanner/camera",
//! method, args)`):
//!
//! - `show` `[codes]`: what the camera sees from now on.
//! - `layout` `[codes]`: the paused views turned; the codes they hold,
//!   placed anew.
//! - `fail` `[code, message?]`: the running cameras stop with an error.
//! - `access` `[state]`: what `Scanner.access()` says from now on.
//! - `answer` `[state]`: what the user answers when asked.
//! - `views` `[]`: each view's camera, `{ running, paused, formats }`.
//!
//! The README's "Testing" section documents them for apps.

use std::{
    collections::{HashSet, VecDeque},
    future::poll_fn,
    sync::{Arc, Mutex, MutexGuard, RwLock},
    task::{Poll, Waker},
};

use nsh_core::{JsonValue, element::codes, fake::Fake, platform::Lifecycle, prelude::*};

use crate::{
    decode::DetectedBarcode,
    format::BarcodeFormat,
    geometry::{Rect, Region},
    module::CameraAccess,
    view::{ScannerViewEvent, ScannerViewProps},
    wire,
};

/// The name tests call the fake by.
pub(crate) const NAME: &str = "nsh-scanner/camera";

/// The fake the headless driver installed.
static INSTALLED: RwLock<Option<FakeCamera>> = RwLock::new(None);

/// The fake camera, in a headless run that installed it.
pub(crate) fn installed() -> Option<FakeCamera> {
    INSTALLED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The fake camera the test shows codes to.
#[derive(Clone, Default)]
pub(crate) struct FakeCamera(Arc<Mutex<Camera>>);

struct Camera {
    /// What `Scanner.access()` says.
    access: CameraAccess,
    /// What the user answers when asked.
    answer: CameraAccess,
    /// What the camera sees.
    in_view: Vec<InView>,
    /// The scanner views of the app, in the order they were made.
    views: Vec<Link>,
    next_view: u64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            access: CameraAccess::Granted,
            answer: CameraAccess::Granted,
            in_view: Vec::new(),
            views: Vec::new(),
            next_view: 0,
        }
    }
}

/// A code in front of the camera.
#[derive(Clone)]
struct InView {
    code: DetectedBarcode,
    /// Whether the test placed it; else it is in the middle of the part
    /// read.
    placed: bool,
}

/// A view's end of the fake: what the test sends it, and what the view
/// says of its camera.
struct Link {
    id: u64,
    inbox: Arc<Mutex<Inbox>>,
    status: Status,
}

#[derive(Clone, Default)]
struct Status {
    running: bool,
    paused: bool,
    formats: Vec<BarcodeFormat>,
    /// How many codes the pause holds.
    held: usize,
}

#[derive(Default)]
struct Inbox {
    commands: VecDeque<Command>,
    waker: Option<Waker>,
}

/// What the test asks of a view's camera.
enum Command {
    /// Read what the camera sees now.
    Look,
    /// The paused view turned: the codes it holds, placed anew.
    Layout(Vec<DetectedBarcode>),
    Fail {
        code: String,
        message: String,
    },
}

impl FakeCamera {
    fn camera(&self) -> MutexGuard<'_, Camera> {
        lock(&self.0)
    }

    /// What `Scanner.access()` says.
    pub(crate) fn access(&self) -> CameraAccess {
        self.camera().access
    }

    /// Asks the user, when the app may still ask: what the camera's access
    /// is then.
    pub(crate) fn ask(&self) -> CameraAccess {
        let mut camera = self.camera();
        if camera.access == CameraAccess::NotDetermined {
            camera.access = camera.answer;
        }
        camera.access
    }

    fn attach(&self) -> (u64, Arc<Mutex<Inbox>>) {
        let mut camera = self.camera();
        let id = camera.next_view;
        camera.next_view += 1;
        let inbox = Arc::<Mutex<Inbox>>::default();
        camera.views.push(Link {
            id,
            inbox: inbox.clone(),
            status: Status::default(),
        });
        (id, inbox)
    }

    fn detach(&self, id: u64) {
        self.camera().views.retain(|link| link.id != id);
    }

    fn report(&self, id: u64, status: Status) {
        if let Some(link) = self.camera().views.iter_mut().find(|link| link.id == id) {
            link.status = status;
        }
    }

    fn in_view(&self) -> Vec<InView> {
        self.camera().in_view.clone()
    }

    /// Sends `command` to the views whose camera `to` picks: how many.
    fn send(&self, to: impl Fn(&Status) -> bool, command: impl Fn() -> Command) -> usize {
        let wakers: Vec<Option<Waker>> = self
            .camera()
            .views
            .iter()
            .filter(|link| to(&link.status))
            .map(|link| {
                let mut inbox = lock(&link.inbox);
                inbox.commands.push_back(command());
                inbox.waker.take()
            })
            .collect();
        let sent = wakers.len();
        wakers.into_iter().flatten().for_each(Waker::wake);
        sent
    }
}

impl Fake for FakeCamera {
    fn install(&self) {
        // A new app: what an earlier one saw and set is gone.
        *self.camera() = Camera::default();
        *INSTALLED.write().unwrap_or_else(|e| e.into_inner()) = Some(self.clone());
    }

    fn call(&self, method: &str, args: &[JsonValue]) -> Result<JsonValue, String> {
        match method {
            "show" => {
                self.camera().in_view = codes_of(args.first())?;
                self.send(|_| true, || Command::Look);
            }
            "layout" => {
                let codes: Vec<DetectedBarcode> = codes_of(args.first())?
                    .into_iter()
                    .map(|code| code.code)
                    .collect();
                let paused = |status: &Status| status.paused && status.held > 0;
                if self.send(paused, || Command::Layout(codes.clone())) == 0 {
                    return Err("no paused ScannerView holds codes to place anew".into());
                }
            }
            "fail" => {
                let code = string(args, 0, "the error's code")?;
                let message = match args.get(1) {
                    None | Some(JsonValue::Null) => "the fake camera failed".to_owned(),
                    Some(_) => string(args, 1, "the error's message")?,
                };
                let command = || Command::Fail {
                    code: code.clone(),
                    message: message.clone(),
                };
                if self.send(|status| status.running, command) == 0 {
                    return Err("no ScannerView's camera runs".into());
                }
            }
            "access" => self.camera().access = access_of(args)?,
            "answer" => self.camera().answer = access_of(args)?,
            "views" => {
                return Ok(self
                    .camera()
                    .views
                    .iter()
                    .map(|link| {
                        JsonValue::from_iter([
                            ("running", JsonValue::Bool(link.status.running)),
                            ("paused", JsonValue::Bool(link.status.paused)),
                            ("formats", wire::formats_json(&link.status.formats)),
                        ])
                    })
                    .collect());
            }
            _ => {
                return Err(format!(
                    "the fake {NAME:?} has no method {method:?} (show, layout, fail, access, answer, \
                     views)"
                ));
            }
        }
        Ok(JsonValue::Null)
    }
}

fn string(args: &[JsonValue], n: usize, what: &str) -> Result<String, String> {
    args.get(n)
        .and_then(JsonValue::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{what} must be a string"))
}

fn access_of(args: &[JsonValue]) -> Result<CameraAccess, String> {
    match string(args, 0, "the access")?.as_str() {
        "granted" => Ok(CameraAccess::Granted),
        "notDetermined" => Ok(CameraAccess::NotDetermined),
        "denied" => Ok(CameraAccess::Denied),
        "unavailable" => Ok(CameraAccess::Unavailable),
        other => Err(format!(
            "no access {other:?} (granted, notDetermined, denied, unavailable)"
        )),
    }
}

/// The codes a test gives, as `onScan` gives them: a `rawValue`; a
/// `format`, `"qr_code"` when left out; a `boundingBox` and `points` in the
/// view's points, the box around the points when only they are given.
fn codes_of(arg: Option<&JsonValue>) -> Result<Vec<InView>, String> {
    let codes = arg
        .and_then(JsonValue::as_array)
        .ok_or("the codes must be an array")?;
    codes
        .iter()
        .enumerate()
        .map(|(n, json)| {
            let mut json = json.clone();
            if let Some(code) = json.as_object_mut() {
                code.entry("format").or_insert_with(|| "qr_code".into());
            }
            let mut code = wire::code_of(&json).ok_or_else(|| {
                format!("code {n} needs a rawValue, and a format the scanner reads: {json}")
            })?;
            let boxed = json.get("boundingBox").is_some();
            if !boxed && !code.points.is_empty() {
                code.bounding_box = Rect::around(&code.points);
            }
            Ok(InView {
                placed: boxed || !code.points.is_empty(),
                code,
            })
        })
        .collect()
}

/// The next command the test sent the view.
async fn next(inbox: &Mutex<Inbox>) -> Command {
    poll_fn(|cx| {
        let mut inbox = lock(inbox);
        match inbox.commands.pop_front() {
            Some(command) => Poll::Ready(command),
            None => {
                inbox.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    })
    .await
}

/// The camera's layer of a [`ScannerView`](crate::ScannerView) in a headless
/// run: it reads what the test shows `fake`, in `region` of a view `size`
/// points large.
pub(crate) fn view_camera(
    fake: FakeCamera,
    props: &ScannerViewProps,
    cx: Scope<ScannerViewEvent>,
    region: Signal<Region>,
    size: Signal<(f32, f32)>,
) -> AnyElement {
    let ScannerViewProps {
        active,
        paused,
        formats,
        accessibility_label,
        ..
    } = *props;
    let (id, inbox) = fake.attach();
    let camera = ViewCamera {
        fake,
        id,
        cx,
        formats,
        region,
        size,
        state: stored(State::default()),
    };
    {
        let camera = camera.clone();
        cleanup(move || camera.fake.detach(id));
    }
    // Told from tasks: after the element is in place, where its handlers
    // hear it.
    {
        let camera = camera.clone();
        effect(move || {
            let running = active.get() && lifecycle() != Lifecycle::Background;
            let camera = camera.clone();
            spawn(async move { camera.run(running) });
        });
    }
    {
        let camera = camera.clone();
        effect(move || {
            let paused = paused.get();
            let camera = camera.clone();
            spawn(async move { camera.pause(paused) });
        });
    }
    {
        let camera = camera.clone();
        effect(move || {
            let _ = formats.get();
            camera.report();
        });
    }
    spawn(async move {
        loop {
            let command = next(&inbox).await;
            camera.obey(command);
        }
    });
    view()
        .absolute()
        .inset_0()
        .accessible(true)
        .optional_label(move || accessibility_label.get())
        .into_element()
}

/// A view's camera on the fake.
#[derive(Clone)]
struct ViewCamera {
    fake: FakeCamera,
    id: u64,
    cx: Scope<ScannerViewEvent>,
    formats: Prop<Vec<BarcodeFormat>>,
    region: Signal<Region>,
    size: Signal<(f32, f32)>,
    state: Stored<State>,
}

#[derive(Default)]
struct State {
    running: bool,
    paused: bool,
    /// The camera started while paused: ready once the pause ends.
    ready_due: bool,
    /// The codes read in the camera's last look, kept for a pause while it
    /// is stopped; `None` before its first.
    frame: Option<Vec<DetectedBarcode>>,
    /// The codes in view told, by format and text.
    seen: HashSet<(BarcodeFormat, String)>,
    /// What the pause told.
    held: Vec<DetectedBarcode>,
}

fn key(code: &DetectedBarcode) -> (BarcodeFormat, String) {
    (code.format, code.raw_value.clone())
}

impl ViewCamera {
    fn emit(&self, event: ScannerViewEvent) {
        self.cx.emit(event);
    }

    fn report(&self) {
        let formats = self.formats.get_untracked();
        let status = self.state.with(|state| Status {
            running: state.running,
            paused: state.paused,
            formats,
            held: state.held.len(),
        });
        self.fake.report(self.id, status);
    }

    /// The camera starts (`running`), as the user lets it, or stops; a
    /// start reads every code in view anew.
    fn run(&self, running: bool) {
        if !running {
            self.state.with(|state| state.running = false);
            self.report();
            return;
        }
        let refused = match self.fake.ask() {
            CameraAccess::Granted => None,
            CameraAccess::Unavailable => {
                Some((codes::UNAVAILABLE, "there is no camera to scan with here"))
            }
            _ => Some(("EACCES", "the user does not let the app use the camera")),
        };
        if let Some((code, message)) = refused {
            self.emit(ScannerViewEvent::Error {
                code: code.into(),
                message: message.into(),
            });
            return;
        }
        let ready = self.state.with(|state| {
            state.running = true;
            state.seen.clear();
            state.ready_due = state.paused;
            !state.paused
        });
        self.report();
        if ready {
            self.emit(ScannerViewEvent::Ready);
        }
        self.look();
    }

    /// The codes the camera reads now: those it sees, in the formats read,
    /// centered in the part read.
    fn readable(&self) -> Vec<DetectedBarcode> {
        let (width, height) = self.size.get_untracked();
        if !(width > 0.0 && height > 0.0) {
            return Vec::new();
        }
        let region = self.region.get_untracked();
        let formats = self.formats.get_untracked();
        let (left, top) = (region.x * width, region.y * height);
        let (right, bottom) = (left + region.width * width, top + region.height * height);
        self.fake
            .in_view()
            .into_iter()
            .filter(|in_view| formats.contains(&in_view.code.format))
            .map(|InView { mut code, placed }| {
                if !placed {
                    code.bounding_box =
                        Rect::new((left + right) / 2.0, (top + bottom) / 2.0, 0.0, 0.0);
                }
                code
            })
            .filter(|code| {
                let b = code.bounding_box;
                let (x, y) = (b.x + b.width / 2.0, b.y + b.height / 2.0);
                (left..=right).contains(&x) && (top..=bottom).contains(&y)
            })
            .collect()
    }

    /// Reads what the camera sees, if it runs and the view is not paused:
    /// the codes not in view the look before are told.
    fn look(&self) {
        let codes = self.readable();
        let fresh = self.state.with(|state| {
            if !state.running || state.paused {
                return Vec::new();
            }
            let mut seen = HashSet::new();
            let fresh = codes
                .iter()
                .filter(|code| seen.insert(key(code)) && !state.seen.contains(&key(code)))
                .cloned()
                .collect();
            state.seen = seen;
            state.frame = Some(codes);
            fresh
        });
        if !fresh.is_empty() {
            self.emit(ScannerViewEvent::Scan { codes: fresh });
        }
    }

    /// The view holds what the camera saw last, and tells its codes; or
    /// goes on, every code in view new again.
    fn pause(&self, paused: bool) {
        let held = self.state.with(|state| {
            if state.paused == paused {
                return None;
            }
            state.paused = paused;
            if paused {
                state.held = state.frame.clone().unwrap_or_default();
            } else {
                state.held.clear();
                state.seen.clear();
            }
            Some(state.held.clone())
        });
        let Some(held) = held else {
            return;
        };
        self.report();
        if paused {
            self.emit(ScannerViewEvent::Paused { codes: held });
            return;
        }
        let ready = self.state.with(|state| {
            let due = state.running && state.ready_due;
            state.ready_due = false;
            due
        });
        if ready {
            self.emit(ScannerViewEvent::Ready);
        }
        self.look();
    }

    fn obey(&self, command: Command) {
        match command {
            Command::Look => self.look(),
            Command::Layout(codes) => {
                let holds = self.state.with(|state| {
                    let holds = state.paused && !state.held.is_empty();
                    if holds {
                        state.held = codes.clone();
                    }
                    holds
                });
                if holds {
                    self.report();
                    self.emit(ScannerViewEvent::PausedLayout { codes });
                }
            }
            Command::Fail { code, message } => {
                let ran = self
                    .state
                    .with(|state| std::mem::replace(&mut state.running, false));
                if ran {
                    self.report();
                    self.emit(ScannerViewEvent::Error { code, message });
                }
            }
        }
    }
}
