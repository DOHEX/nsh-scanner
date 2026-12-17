//! A camera's frames to the codes that came into view.
//!
//! The camera's thread offers each frame ([`Feeder::offer`]): it is cut to
//! the scan area and stood upright as it is copied, and replaces a frame
//! the decoder has not read yet. One decoding thread reads the newest
//! frame, so a slow decode costs frames, never latency. A code still in
//! view is not told again ([`Seen`]); each start and stop of the camera
//! ([`Pipeline::reset`]) and each pause ([`Pipeline::pause`]) tells every
//! code anew.
//!
//! Each frame is also kept whole, in color ([`Picture`]), for a pause:
//! the newest frame codes were read in, and the newest frame read since,
//! kept while the camera is stopped too. A paused view holds the first if
//! codes were read lately, the frame the app most likely paused for, else
//! the second; the decoding thread hands its picture to the view to show
//! ([`Report::Still`]), then reads it again, thoroughly, and tells all its
//! codes, placed in it ([`Report::Held`]), whatever the camera does
//! meanwhile. The view showing the frame another way while paused (turned
//! with the display, resized; [`Feeder::view_changed`]) tells them again,
//! placed anew ([`Report::HeldLayout`]).

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, MutexGuard, Weak},
    thread,
    time::{Duration, Instant},
};

use crate::{
    decode::{Decoder, DecoderOptions, DetectedBarcode, Effort},
    format::BarcodeFormat,
    geometry::{Fill, Region, Window, turned},
    image::{LumaImage, Rotation},
    picture::{Chroma, Picture},
};

/// How long a code must be out of view to be told again when it comes
/// back.
const GONE: Duration = Duration::from_secs(1);

/// How long after codes were read a pause holds the frame they were read
/// in, rather than the newest: longer than an app takes to pause for a
/// code, short enough not to go far back.
const LATELY: Duration = Duration::from_millis(500);

/// What the scanner looks for, and where in its view.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Config {
    /// The formats read.
    pub(crate) formats: Vec<BarcodeFormat>,
    /// The part of the view read, in fractions of the view.
    pub(crate) scan_area: Region,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            formats: vec![BarcodeFormat::QrCode],
            scan_area: Region::WHOLE,
        }
    }
}

/// A frame whole, for a pause to hold.
struct Shot {
    picture: Picture,
    /// The turn that stands the picture upright.
    rotation: Rotation,
    /// How the frame fills the view the codes are placed in.
    fill: Fill,
    /// The scan area, in fractions of the upright frame.
    region: Region,
}

/// A frame waiting for the decoder: its window's pixels, upright.
struct Frame {
    pixels: Vec<u8>,
    window: Window,
    shot: Shot,
    /// The start of the camera it was taken in.
    session: u64,
}

/// What the decoding thread does next.
enum Job {
    /// Reads a frame of the camera's.
    Read(Frame),
    /// Shows, then reads thoroughly, the frame a pause holds, if it holds
    /// one.
    Hold {
        shot: Option<Shot>,
        /// The pause's number.
        pause: u64,
    },
    /// Tells the codes of the frame held again, placed as the view shows
    /// it now, if that changed since they were told.
    Place,
}

/// How the view shows the camera's frames: the turn that stands them
/// upright, and the view's size in points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    rotation: Rotation,
    view: (f32, f32),
}

/// The codes of the frame a pause holds, to place again when the view
/// shows it another way.
struct HeldCodes {
    /// In the frame's upright pixels, as it was read.
    codes: Vec<DetectedBarcode>,
    /// The frame's size as stored.
    stored: (u32, u32),
    /// The turn that stood the frame upright as it was read.
    rotation: Rotation,
    /// Whether the view shows the frame left for right (a front
    /// camera's), however it turns.
    mirrored: bool,
    /// How the view showed the frame when the codes were last told.
    told: Shown,
}

impl HeldCodes {
    /// The codes placed where the view shows them as `shown`; `None` in a
    /// view not laid out.
    fn placed(&self, shown: Shown) -> Option<Vec<DetectedBarcode>> {
        let fill = Fill::new(shown.rotation.upright_size(self.stored), shown.view)?
            .mirrored(self.mirrored);
        let place = |point| fill.to_view(turned(point, self.stored, self.rotation, shown.rotation));
        Some(
            self.codes
                .iter()
                .map(|code| code.clone().placed(place))
                .collect(),
        )
    }
}

/// What the pipeline tells.
#[derive(Debug, PartialEq)]
pub(crate) enum Report<'a> {
    /// The codes that came into view.
    Scan(Vec<DetectedBarcode>),
    /// The picture of the frame pause `pause` holds, to show over the
    /// view: `width` × `height` pixels as the camera stores them (they
    /// stand upright turned as its frames do), four bytes of RGBA each.
    Still {
        pause: u64,
        rgba: &'a [u8],
        width: u32,
        height: u32,
    },
    /// All the codes of the frame held, none perhaps, after its picture;
    /// none when the pause holds no frame.
    Held(Vec<DetectedBarcode>),
    /// The codes [`Report::Held`] told (some), placed anew: the view shows
    /// the frame held another way since.
    HeldLayout(Vec<DetectedBarcode>),
}

#[derive(Default)]
struct State {
    config: Config,
    /// Changes with `config`: the decoder is made again.
    config_version: u64,
    /// What the decoding thread does next.
    pending: Option<Job>,
    /// Buffers of windows read, for the next ones.
    spare: Vec<Vec<u8>>,
    /// Pictures no longer kept, for the next frames.
    spare_pictures: Vec<Picture>,
    /// The newest frame codes were read in, and when.
    last_read: Option<(Shot, Instant)>,
    /// The newest frame read since `last_read`'s, without codes (or
    /// offered while no format is read).
    last: Option<Shot>,
    /// Changes with each start and stop of the camera, and each pause:
    /// frames and codes of an earlier one are left.
    session: u64,
    /// The view holds a frame: frames offered are left.
    paused: bool,
    /// The pauses so far: the number of the one the view is in, while
    /// paused.
    pauses: u64,
    /// How the view shows frames, as the camera last told.
    shown: Option<Shown>,
    /// The codes of the frame the view holds, once told, while it holds
    /// it.
    held_codes: Option<HeldCodes>,
    /// The view went: no more frames, no more codes.
    stopped: bool,
}

impl State {
    /// Keeps `shot`'s picture for a frame to come.
    fn recycle(&mut self, shot: Shot) {
        self.spare_pictures.push(shot.picture);
    }

    fn drop_pending(&mut self) {
        match self.pending.take() {
            Some(Job::Read(frame)) => {
                self.spare.push(frame.pixels);
                self.recycle(frame.shot);
            }
            Some(Job::Hold {
                shot: Some(shot), ..
            }) => self.put_back(shot),
            Some(Job::Hold { shot: None, .. } | Job::Place) | None => {}
        }
    }

    /// Drops the frame waiting to be read, if one is; a pause's frame
    /// stays.
    fn drop_read(&mut self) {
        if matches!(self.pending, Some(Job::Read(_))) {
            self.drop_pending();
        }
    }

    /// Forgets the frames kept for a pause.
    fn forget_shots(&mut self) {
        if let Some((shot, _)) = self.last_read.take() {
            self.recycle(shot);
        }
        if let Some(shot) = self.last.take() {
            self.recycle(shot);
        }
    }

    /// `shot`, read at `now`, is the newest frame codes were read in.
    fn read_in(&mut self, shot: Shot, now: Instant) {
        self.forget_shots();
        self.last_read = Some((shot, now));
    }

    /// `shot` is the newest frame, without codes.
    fn newest(&mut self, shot: Shot) {
        if let Some(old) = self.last.replace(shot) {
            self.recycle(old);
        }
    }

    /// The frame a pause at `now` holds, taken, the others forgotten: the
    /// newest codes were read in, if they were read lately, else the
    /// newest.
    fn take_held(&mut self, now: Instant) -> Option<Shot> {
        let lately = matches!(&self.last_read, Some((_, at)) if now.duration_since(*at) <= LATELY);
        let held = if lately || self.last.is_none() {
            self.last_read.take().map(|(shot, _)| shot)
        } else {
            self.last.take()
        };
        self.forget_shots();
        held
    }

    /// `shot`, a pause's, is the newest frame again, for a pause before
    /// the next frame: unless a frame came since.
    fn put_back(&mut self, shot: Shot) {
        if self.last.is_none() && self.last_read.is_none() {
            self.last = Some(shot);
        } else {
            self.recycle(shot);
        }
    }

    /// Whether the view still holds the frame of pause `pause`.
    fn holds(&self, pause: u64) -> bool {
        !self.stopped && self.paused && self.pauses == pause
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        // A panic while locked leaves plain data behind: carry on with it.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The decoding thread of one view, and what it reads.
pub(crate) struct Pipeline {
    shared: Arc<Shared>,
}

impl Pipeline {
    /// Starts the decoding thread, which calls `tell` with the codes that
    /// came into view, and with the picture and codes of the frame a pause
    /// holds, codes placed in the view's points, on its own thread. Fails
    /// when the system makes no thread for it.
    pub(crate) fn start(tell: impl Fn(Report<'_>) + Send + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
        });
        let decoding = shared.clone();
        thread::Builder::new()
            .name("nsh-scanner".into())
            .spawn(move || decode_frames(&decoding, tell))?;
        Ok(Self { shared })
    }

    /// What the camera's thread offers frames to.
    pub(crate) fn feeder(&self) -> Feeder {
        Feeder(Arc::downgrade(&self.shared))
    }

    /// Reads `config` from the next frame on.
    pub(crate) fn configure(&self, config: Config) {
        let mut state = self.shared.state();
        if state.config != config {
            state.config = config;
            state.config_version += 1;
            // Cut to the old scan area.
            state.drop_read();
        }
    }

    /// The camera started or stopped: a frame not read yet and the codes
    /// of one being read are dropped, and every code is new again. The
    /// frames kept stay, for a pause while the camera is stopped, and a
    /// pause goes on as it would.
    pub(crate) fn reset(&self) {
        let mut state = self.shared.state();
        state.session += 1;
        state.drop_read();
    }

    /// The view holds a frame (`paused`), or goes on: while paused no
    /// frame is read, the codes of one being read are dropped, and after
    /// it every code is new again. Pausing holds a frame kept, if there is
    /// one (the camera's last, if it is stopped), and tells its picture,
    /// then its codes (none without a frame), whether the camera stops or
    /// starts meanwhile or not. The pause's number, which its picture
    /// carries ([`Report::Still`]).
    pub(crate) fn pause(&self, paused: bool) -> u64 {
        let mut state = self.shared.state();
        if state.paused != paused {
            state.paused = paused;
            state.session += 1;
            state.drop_pending();
            state.held_codes = None;
            if paused {
                state.pauses += 1;
                let shot = state.take_held(Instant::now());
                let pause = state.pauses;
                state.pending = Some(Job::Hold { shot, pause });
                self.shared.wake.notify_one();
            }
        }
        state.pauses
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.stopped = true;
        state.drop_pending();
        // The thread ends after the frame it reads, telling nothing.
        self.shared.wake.notify_all();
    }
}

/// Where the camera offers frames, and tells how its view shows them; it
/// holds the pipeline only while it does.
#[derive(Clone)]
pub(crate) struct Feeder(Weak<Shared>);

impl Feeder {
    /// The view shows the camera's frames turned by `rotation` to stand
    /// upright, `view` points large: the codes told of a frame the view
    /// holds are told again, placed anew, when that changed.
    pub(crate) fn view_changed(&self, rotation: Rotation, view: (f32, f32)) {
        let Some(shared) = self.0.upgrade() else {
            return;
        };
        let shown = Shown { rotation, view };
        let mut state = shared.state();
        if state.shown == Some(shown) {
            return;
        }
        state.shown = Some(shown);
        // A pause's frame still to read is placed as it is read, then
        // anew.
        if state.held_codes.is_some() && state.pending.is_none() {
            state.pending = Some(Job::Place);
            shared.wake.notify_one();
        }
    }

    /// Offers `image`, a frame shown filling a view of `view` points, left
    /// for right if `mirrored` (a front camera's), with its `chroma`: its
    /// scan area, upright, is what the decoder reads next, and the frame is
    /// kept whole for a pause. A view not laid out yet takes nothing, nor a
    /// paused one. False once the pipeline stopped.
    pub(crate) fn offer(
        &self,
        image: &LumaImage<'_>,
        chroma: Option<Chroma<'_>>,
        view: (f32, f32),
        mirrored: bool,
    ) -> bool {
        let Some(shared) = self.0.upgrade() else {
            return false;
        };
        let Some(fill) = Fill::new(image.upright_size(), view).map(|fill| fill.mirrored(mirrored))
        else {
            return true;
        };
        let (scan_area, reads, session, mut pixels, mut picture) = {
            let mut state = shared.state();
            if state.stopped {
                return false;
            }
            if state.paused {
                return true;
            }
            let pixels = state.spare.pop().unwrap_or_default();
            let picture = state.spare_pictures.pop().unwrap_or_default();
            let reads = !state.config.formats.is_empty();
            (
                state.config.scan_area,
                reads,
                state.session,
                pixels,
                picture,
            )
        };
        let region = fill.region(scan_area);
        let window = Window::of(image, region).filter(|_| reads);
        // Copied unlocked: the decoder takes the frame before while this
        // one is copied.
        if let Some(window) = window {
            window.copy(image, &mut pixels);
        }
        picture.copy(image, chroma);
        let shot = Shot {
            picture,
            rotation: image.rotation(),
            fill,
            region,
        };
        let mut state = shared.state();
        if state.stopped {
            return false;
        }
        if state.session != session || state.config.scan_area != scan_area {
            state.spare.push(pixels);
            state.recycle(shot);
            return true;
        }
        match window {
            Some(window) => {
                state.drop_pending();
                state.pending = Some(Job::Read(Frame {
                    pixels,
                    window,
                    shot,
                    session,
                }));
                shared.wake.notify_one();
            }
            // Nothing to read: kept as it is.
            None => {
                state.spare.push(pixels);
                state.newest(shot);
            }
        }
        true
    }
}

/// The decoding thread: the newest frame, again and again, and the frame
/// a pause holds, until the pipeline stops.
fn decode_frames(shared: &Shared, tell: impl Fn(Report<'_>)) {
    let mut decoder = Reader::default();
    let mut seen = Seen::default();
    let mut rgba = Vec::new();
    loop {
        let (job, formats, version) = {
            let mut state = shared.state();
            loop {
                if state.stopped {
                    return;
                }
                if let Some(job) = state.pending.take() {
                    break (job, state.config.formats.clone(), state.config_version);
                }
                state = shared.wake.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        };
        match job {
            Job::Read(mut frame) => {
                let codes = decoder.read(
                    (version, Effort::Fast),
                    formats,
                    &mut frame.pixels,
                    frame.window,
                );
                let now = Instant::now();
                let read_in = !codes.is_empty();
                let fresh = seen.fresh(frame.session, codes, now);
                let fill = frame.shot.fill;
                {
                    let mut state = shared.state();
                    state.spare.push(frame.pixels);
                    if state.stopped {
                        return;
                    }
                    // The camera stopped, started again or paused while this
                    // frame was read.
                    if state.session != frame.session {
                        state.recycle(frame.shot);
                        continue;
                    }
                    if read_in {
                        state.read_in(frame.shot, now);
                    } else {
                        state.newest(frame.shot);
                    }
                }
                if !fresh.is_empty() {
                    tell(Report::Scan(placed(fresh, fill)));
                }
            }
            Job::Hold { shot: None, pause } => {
                if shared.state().holds(pause) {
                    tell(Report::Held(Vec::new()));
                }
            }
            Job::Hold {
                shot: Some(shot),
                pause,
            } => {
                shot.picture.to_rgba(&mut rgba);
                if !shared.state().holds(pause) {
                    shared.state().put_back(shot);
                    continue;
                }
                tell(Report::Still {
                    pause,
                    rgba: &rgba,
                    width: shot.picture.width(),
                    height: shot.picture.height(),
                });
                // Read once, and the user waits on it: thoroughly.
                let mut pixels = shared.state().spare.pop().unwrap_or_default();
                let codes = shot
                    .picture
                    .luma()
                    .map(|image| image.rotated(shot.rotation))
                    .and_then(|image| {
                        let window = Window::of(&image, shot.region)?;
                        window.copy(&image, &mut pixels);
                        Some(window)
                    })
                    .map_or_else(Vec::new, |window| {
                        decoder.read((version, Effort::Thorough), formats, &mut pixels, window)
                    });
                let fill = shot.fill;
                let read_as = Shown {
                    rotation: shot.rotation,
                    view: fill.view(),
                };
                let stored = (shot.picture.width(), shot.picture.height());
                let current = {
                    let mut state = shared.state();
                    state.spare.push(pixels);
                    if state.stopped {
                        return;
                    }
                    state.put_back(shot);
                    let current = state.holds(pause);
                    if current && !codes.is_empty() {
                        state.held_codes = Some(HeldCodes {
                            codes: codes.clone(),
                            stored,
                            rotation: read_as.rotation,
                            mirrored: fill.is_mirrored(),
                            told: read_as,
                        });
                        // The view turned since the frame was read: placed
                        // anew next.
                        if state.shown.is_some_and(|shown| shown != read_as)
                            && state.pending.is_none()
                        {
                            state.pending = Some(Job::Place);
                        }
                    }
                    current
                };
                if current {
                    tell(Report::Held(placed(codes, fill)));
                }
            }
            Job::Place => {
                let codes = {
                    let mut state = shared.state();
                    let shown = state.shown;
                    state
                        .held_codes
                        .as_mut()
                        .zip(shown)
                        .filter(|(held, shown)| held.told != *shown)
                        .and_then(|(held, shown)| {
                            let codes = held.placed(shown)?;
                            held.told = shown;
                            Some(codes)
                        })
                };
                if let Some(codes) = codes {
                    tell(Report::HeldLayout(codes));
                }
            }
        }
    }
}

/// `codes` placed in the view `fill` fills.
fn placed(codes: Vec<DetectedBarcode>, fill: Fill) -> Vec<DetectedBarcode> {
    codes
        .into_iter()
        .map(|code| code.placed(|point| fill.to_view(point)))
        .collect()
}

/// The decoding thread's decoder, made again when the formats or the
/// effort change.
#[derive(Default)]
struct Reader(Option<((u64, Effort), Decoder)>);

impl Reader {
    /// The codes in `pixels`, `window`'s copy, read with `made` (the
    /// config's version and the effort) for `formats`.
    fn read(
        &mut self,
        made: (u64, Effort),
        formats: Vec<BarcodeFormat>,
        pixels: &mut [u8],
        window: Window,
    ) -> Vec<DetectedBarcode> {
        let decoder = match &mut self.0 {
            Some((made_with, decoder)) if *made_with == made => decoder,
            _ => {
                let options = DecoderOptions {
                    formats,
                    effort: made.1,
                    ..DecoderOptions::default()
                };
                &mut self.0.insert((made, Decoder::new(options))).1
            }
        };
        // A frame the reader panics on finds none: the decoder starts over.
        decoder.decode_window(pixels, window)
    }
}

/// The codes in view, by when each was last read, and the linear codes
/// read in the frame before that are not in view yet.
///
/// A linear code (EAN, UPC, Code 128 and the like) carries one check
/// digit at most: stripes that are no code (wood grain, a fabric, a
/// grille) read as a short one now and then, a frame here and there. So
/// one comes into view only once two frames in a row read it; a 2D code,
/// whose error correction such stripes do not pass, at once.
#[derive(Default)]
struct Seen {
    session: u64,
    last: HashMap<(BarcodeFormat, Vec<u8>), Instant>,
    /// The linear codes of the frame read before, not in view yet.
    candidates: HashSet<(BarcodeFormat, Vec<u8>)>,
}

impl Seen {
    /// Of `codes`, read at `now`, those that came into view: not in view
    /// the moment before (unread for [`GONE`] or more, or not read since
    /// the camera started), and for a linear code, read in the frame
    /// before too.
    fn fresh(
        &mut self,
        session: u64,
        codes: Vec<DetectedBarcode>,
        now: Instant,
    ) -> Vec<DetectedBarcode> {
        if session != self.session {
            self.session = session;
            self.last.clear();
            self.candidates.clear();
        }
        self.last.retain(|_, at| now.duration_since(*at) < GONE);
        let before = std::mem::take(&mut self.candidates);
        codes
            .into_iter()
            .filter(|code| {
                let key = (code.format, code.bytes.clone());
                if let Some(at) = self.last.get_mut(&key) {
                    *at = now;
                    return false;
                }
                if code.format.is_linear() && !before.contains(&key) {
                    self.candidates.insert(key);
                    return false;
                }
                self.last.insert(key, now);
                true
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::geometry::Point;

    fn code(value: &str) -> DetectedBarcode {
        DetectedBarcode {
            raw_value: value.into(),
            bytes: value.as_bytes().to_vec(),
            format: BarcodeFormat::QrCode,
            ..DetectedBarcode::default()
        }
    }

    fn values(codes: &[DetectedBarcode]) -> Vec<&str> {
        codes.iter().map(|c| c.raw_value.as_str()).collect()
    }

    #[test]
    fn a_code_in_view_is_told_once_and_again_after_it_was_gone() {
        let mut seen = Seen::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert_eq!(values(&seen.fresh(0, vec![code("a")], at(0))), ["a"]);
        // Still in view, read on and off.
        assert!(seen.fresh(0, vec![code("a")], at(500)).is_empty());
        assert!(seen.fresh(0, vec![code("a")], at(1400)).is_empty());
        // Another code beside it is new.
        assert_eq!(
            values(&seen.fresh(0, vec![code("a"), code("b")], at(1500))),
            ["b"]
        );
        // Unread for a second since 1500: gone, and new when it comes back.
        assert_eq!(values(&seen.fresh(0, vec![code("a")], at(2600))), ["a"]);
        // The same text in another format is another code.
        let ean = linear("a");
        assert!(seen.fresh(0, vec![ean.clone()], at(2700)).is_empty());
        assert_eq!(values(&seen.fresh(0, vec![ean], at(2733))), ["a"]);
    }

    /// Codes are told apart by their bytes: two binary codes read as one
    /// text are two codes.
    #[test]
    fn codes_of_one_text_in_other_bytes_are_two_codes() {
        let mut seen = Seen::default();
        let now = Instant::now();
        let binary = |byte: u8| DetectedBarcode {
            bytes: vec![byte],
            ..code("?")
        };
        let told = seen.fresh(0, vec![binary(0x80), binary(0x81)], now);
        assert_eq!(told.len(), 2);
        assert!(seen.fresh(0, vec![binary(0x80)], now).is_empty());
    }

    fn linear(value: &str) -> DetectedBarcode {
        DetectedBarcode {
            format: BarcodeFormat::Ean8,
            ..code(value)
        }
    }

    #[test]
    fn a_linear_code_comes_into_view_once_two_frames_in_a_row_read_it() {
        let mut seen = Seen::default();
        let start = Instant::now();
        let at = |frame: u64| start + Duration::from_millis(frame * 33);
        // Stripes read as a code in a frame here and there: never told.
        assert!(seen.fresh(0, vec![linear("1234")], at(0)).is_empty());
        assert!(seen.fresh(0, vec![], at(1)).is_empty());
        assert!(seen.fresh(0, vec![linear("1234")], at(2)).is_empty());
        assert!(seen.fresh(0, vec![linear("9876")], at(3)).is_empty());
        // A code read in two frames in a row is told, once; a 2D code beside
        // it at once.
        assert_eq!(
            values(&seen.fresh(0, vec![linear("9876"), code("q")], at(4))),
            ["9876", "q"]
        );
        assert!(seen.fresh(0, vec![linear("9876")], at(5)).is_empty());
        // Missed in a frame while in view, it stays in view.
        assert!(seen.fresh(0, vec![], at(6)).is_empty());
        assert!(seen.fresh(0, vec![linear("9876")], at(7)).is_empty());
        // After a start, two frames again.
        assert!(seen.fresh(1, vec![linear("9876")], at(8)).is_empty());
        assert_eq!(
            values(&seen.fresh(1, vec![linear("9876")], at(9))),
            ["9876"]
        );
    }

    #[test]
    fn every_code_is_new_after_the_camera_starts_again() {
        let mut seen = Seen::default();
        let now = Instant::now();
        assert_eq!(values(&seen.fresh(0, vec![code("a")], now)), ["a"]);
        assert_eq!(values(&seen.fresh(1, vec![code("a")], now)), ["a"]);
    }

    /// A QR photo, 240 × 240, and its text.
    fn photo() -> (image::GrayImage, String) {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zxing/qrcode-5");
        (
            image::open(dir.join("01.png")).unwrap().to_luma8(),
            std::fs::read_to_string(dir.join("01.txt")).unwrap(),
        )
    }

    fn told(rx: &mpsc::Receiver<Vec<DetectedBarcode>>) -> Option<Vec<DetectedBarcode>> {
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    /// A report, owned, to send across threads.
    #[derive(Debug, PartialEq)]
    enum Told {
        Scan(Vec<DetectedBarcode>),
        /// The size of the picture held, and whether any of it is dark.
        Still((u32, u32), bool),
        Held(Vec<DetectedBarcode>),
        HeldLayout(Vec<DetectedBarcode>),
    }

    impl Told {
        fn of(report: Report<'_>) -> Self {
            match report {
                Report::Scan(codes) => Self::Scan(codes),
                Report::Still {
                    rgba,
                    width,
                    height,
                    ..
                } => Self::Still(
                    (width, height),
                    rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[0] < 128),
                ),
                Report::Held(codes) => Self::Held(codes),
                Report::HeldLayout(codes) => Self::HeldLayout(codes),
            }
        }
    }

    /// `codes` are `wanted`, their points within a pixel and a half: the
    /// same corners, in the same order.
    fn near(codes: &[DetectedBarcode], wanted: &[DetectedBarcode]) {
        assert_eq!(values(codes), values(wanted));
        for (code, wanted) in codes.iter().zip(wanted) {
            assert_eq!(code.points.len(), wanted.points.len());
            let close =
                |(p, q): (&Point, &Point)| (p.x - q.x).abs() <= 1.5 && (p.y - q.y).abs() <= 1.5;
            assert!(
                code.points.iter().zip(&wanted.points).all(close),
                "{:?} is not near {:?}",
                code.points,
                wanted.points
            );
        }
    }

    /// While paused, the view turning or resizing tells the codes of the
    /// frame held again, where it shows them now: where a read of the
    /// frame standing that way finds them. The view as it was tells
    /// nothing, nor one that changes after the pause.
    #[test]
    fn a_paused_view_that_turns_tells_its_codes_placed_anew() {
        let (photo, text) = photo();
        let image = LumaImage::new(photo.as_raw(), 240, 240).unwrap();
        let read = |rotation| {
            let options = DecoderOptions {
                effort: Effort::Thorough,
                ..DecoderOptions::default()
            };
            Decoder::new(options).decode(&image.rotated(rotation))
        };
        let (tx, rx) = mpsc::channel();
        let pipeline = Pipeline::start(move |report| tx.send(Told::of(report)).unwrap()).unwrap();
        let feeder = pipeline.feeder();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let quiet = || assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());

        feeder.view_changed(Rotation::Clockwise90, (240.0, 240.0));
        assert!(feeder.offer(
            &image.rotated(Rotation::Clockwise90),
            None,
            (240.0, 240.0),
            false
        ));
        let Told::Scan(scanned) = next() else {
            panic!("a scan first");
        };
        assert_eq!(values(&scanned), [text.as_str()]);
        pipeline.pause(true);
        assert!(matches!(next(), Told::Still(..)));
        let Told::Held(held) = next() else {
            panic!("the codes held");
        };
        near(&held, &read(Rotation::Clockwise90));
        feeder.view_changed(Rotation::Clockwise90, (240.0, 240.0));
        quiet();

        // The display turned a quarter back: the frame stands as stored.
        feeder.view_changed(Rotation::Upright, (240.0, 240.0));
        let Told::HeldLayout(upright) = next() else {
            panic!("placed anew");
        };
        near(&upright, &read(Rotation::Upright));
        // Half as wide: the frame overflows the view by 60 points a side.
        feeder.view_changed(Rotation::Upright, (120.0, 240.0));
        let Told::HeldLayout(narrow) = next() else {
            panic!("placed anew");
        };
        let shifted: Vec<Point> = upright[0]
            .points
            .iter()
            .map(|p| Point::new(p.x - 60.0, p.y))
            .collect();
        assert_eq!(narrow[0].points, shifted);

        pipeline.pause(false);
        feeder.view_changed(Rotation::Clockwise180, (240.0, 240.0));
        quiet();
    }

    /// A front camera's frames are read as the camera stores them, its
    /// preview showing them left for right: codes are placed where the
    /// mirror image shows them, when read live, held, and placed anew; and
    /// a scan area on one side of the view reads that side of the mirror
    /// image.
    #[test]
    fn a_mirrored_view_places_codes_where_its_mirror_image_shows_them() {
        let (photo, text) = photo();
        let image = LumaImage::new(photo.as_raw(), 240, 240).unwrap();
        let read = |rotation| {
            let options = DecoderOptions {
                effort: Effort::Thorough,
                ..DecoderOptions::default()
            };
            Decoder::new(options).decode(&image.rotated(rotation))
        };
        let mirror = |codes: Vec<DetectedBarcode>| -> Vec<DetectedBarcode> {
            codes
                .into_iter()
                .map(|code| code.placed(|p| Point::new(240.0 - p.x, p.y)))
                .collect()
        };
        let (tx, rx) = mpsc::channel();
        let pipeline = Pipeline::start(move |report| tx.send(Told::of(report)).unwrap()).unwrap();
        let feeder = pipeline.feeder();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();

        feeder.view_changed(Rotation::Upright, (240.0, 240.0));
        assert!(feeder.offer(&image, None, (240.0, 240.0), true));
        let Told::Scan(scanned) = next() else {
            panic!("a scan first");
        };
        assert_eq!(values(&scanned), [text.as_str()]);
        near(&scanned, &mirror(read(Rotation::Upright)));

        pipeline.pause(true);
        assert!(matches!(next(), Told::Still(..)));
        let Told::Held(held) = next() else {
            panic!("the codes held");
        };
        near(&held, &mirror(read(Rotation::Upright)));
        // The display turned: still a mirror image, standing anew.
        feeder.view_changed(Rotation::Clockwise90, (240.0, 240.0));
        let Told::HeldLayout(turned) = next() else {
            panic!("placed anew");
        };
        near(&turned, &mirror(read(Rotation::Clockwise90)));
        pipeline.pause(false);

        // The code on the left of a frame twice as wide, shown on the
        // right of the mirror image: the right half of the view reads it,
        // the left half does not.
        let wide: Vec<u8> = photo
            .as_raw()
            .chunks(240)
            .flat_map(|row| row.iter().copied().chain([255; 240]))
            .collect();
        let wide = LumaImage::new(&wide, 480, 240).unwrap();
        for (area, reads) in [
            (Region::new(0.5, 0.0, 0.5, 1.0), true),
            (Region::new(0.0, 0.0, 0.5, 1.0), false),
        ] {
            pipeline.reset();
            pipeline.configure(Config {
                scan_area: area,
                ..Config::default()
            });
            assert!(feeder.offer(&wide, None, (480.0, 240.0), true));
            match rx.recv_timeout(Duration::from_millis(1500)) {
                Ok(Told::Scan(codes)) => {
                    assert!(reads, "{area:?} read {codes:?}");
                    assert!(codes[0].bounding_box.x >= 240.0, "{codes:?}");
                }
                Ok(other) => panic!("{other:?}"),
                Err(_) => assert!(!reads, "{area:?} read nothing"),
            }
        }
    }

    #[test]
    fn frames_tell_the_codes_that_came_into_view_placed_in_the_view() {
        let (photo, text) = photo();
        let image = LumaImage::new(photo.as_raw(), 240, 240).unwrap();
        let alone = crate::decode::Decoder::new(DecoderOptions::default()).decode(&image);
        assert_eq!(alone.len(), 1);

        let (tx, rx) = mpsc::channel();
        let pipeline = Pipeline::start(move |report| {
            if let Report::Scan(codes) = report {
                tx.send(codes).unwrap();
            }
        })
        .unwrap();
        let feeder = pipeline.feeder();
        // A view half the frame's size: points are half its pixels.
        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        let codes = told(&rx).unwrap();
        assert_eq!(values(&codes), [text.as_str()]);
        let halved: Vec<Point> = alone[0]
            .points
            .iter()
            .map(|p| Point::new(p.x / 2.0, p.y / 2.0))
            .collect();
        assert_eq!(codes[0].points, halved);

        // Still in view: not told again, until the camera starts again.
        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
        pipeline.reset();
        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        assert_eq!(values(&told(&rx).unwrap()), [text.as_str()]);

        // A scan area beside the code reads nothing.
        pipeline.reset();
        pipeline.configure(Config {
            scan_area: Region::new(0.0, 0.0, 0.1, 0.1),
            ..Config::default()
        });
        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());

        // Once stopped, offers are refused.
        drop(pipeline);
        assert!(!feeder.offer(&image, None, (120.0, 120.0), false));
    }

    /// A pause holds the frame the code was read in: its picture is told,
    /// then all its codes, the one told already too, placed as the scan
    /// placed it. While paused no frame is read; after it the code in view
    /// is new, so an app that paused for it hears it again.
    #[test]
    fn a_pause_shows_and_tells_the_frame_a_code_was_read_in() {
        let (photo, text) = photo();
        let image = LumaImage::new(photo.as_raw(), 240, 240).unwrap();
        let (tx, rx) = mpsc::channel();
        let pipeline = Pipeline::start(move |report| tx.send(Told::of(report)).unwrap()).unwrap();
        let feeder = pipeline.feeder();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(feeder.offer(&image, None, (240.0, 240.0), false));
        let Told::Scan(scanned) = next() else {
            panic!("a scan first");
        };
        assert_eq!(values(&scanned), [text.as_str()]);

        pipeline.pause(true);
        assert_eq!(next(), Told::Still((240, 240), true));
        assert_eq!(next(), Told::Held(scanned.clone()));
        assert!(feeder.offer(&image, None, (240.0, 240.0), false));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());

        pipeline.pause(false);
        assert!(feeder.offer(&image, None, (240.0, 240.0), false));
        assert_eq!(next(), Told::Scan(scanned));
    }

    /// `paused` and the camera's running are apart: a pause while the
    /// camera is stopped holds its last frame, so the app may pause and
    /// stop it in either order, and a pause is told even when the camera
    /// stops and starts again right after. A pause before the next frame
    /// holds the same frame again. Before any frame there is nothing to
    /// hold, and no codes.
    #[test]
    fn a_pause_holds_the_last_frame_whatever_the_camera_does() {
        let (photo, text) = photo();
        let image = LumaImage::new(photo.as_raw(), 240, 240).unwrap();
        let (tx, rx) = mpsc::channel();
        let pipeline = Pipeline::start(move |report| tx.send(Told::of(report)).unwrap()).unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        pipeline.pause(true);
        assert_eq!(next(), Told::Held(vec![]));
        pipeline.pause(false);

        assert!(pipeline.feeder().offer(&image, None, (240.0, 240.0), false));
        let Told::Scan(scanned) = next() else {
            panic!("a scan first");
        };
        assert_eq!(values(&scanned), [text.as_str()]);
        let holds = || {
            assert_eq!(next(), Told::Still((240, 240), true));
            assert_eq!(next(), Told::Held(scanned.clone()));
        };
        // Stopped, then paused.
        pipeline.reset();
        pipeline.pause(true);
        holds();
        // Again, no frame between.
        pipeline.pause(false);
        pipeline.pause(true);
        holds();
        // Paused, then stopped and started again at once.
        pipeline.pause(false);
        pipeline.pause(true);
        pipeline.reset();
        pipeline.reset();
        holds();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
    }

    /// A shot told apart by its picture's width.
    fn shot(width: u32) -> Shot {
        let pixels = vec![0; width as usize];
        let mut picture = Picture::default();
        picture.copy(&LumaImage::new(&pixels, width, 1).unwrap(), None);
        Shot {
            picture,
            rotation: Rotation::Upright,
            fill: Fill::new((width, 1), (1.0, 1.0)).unwrap(),
            region: Region::WHOLE,
        }
    }

    /// The frame codes were read in is held over a newer one without them
    /// while it is recent, the newer after; the frame held, put back, is
    /// held again, unless a frame came since.
    #[test]
    fn a_pause_holds_the_frame_codes_were_read_in_lately_else_the_newest() {
        let read = Instant::now();
        let held = |state: &mut State, after: Duration| {
            state
                .take_held(read + after)
                .map(|shot| shot.picture.width())
        };
        let mut state = State::default();
        state.read_in(shot(1), read);
        state.newest(shot(2));
        assert_eq!(held(&mut state, LATELY), Some(1));
        assert_eq!(held(&mut state, LATELY), None);

        state.read_in(shot(1), read);
        state.newest(shot(2));
        assert_eq!(held(&mut state, LATELY * 2), Some(2));
        // Read long ago, and nothing newer: still the newest frame.
        state.read_in(shot(1), read);
        assert_eq!(held(&mut state, LATELY * 2), Some(1));

        state.put_back(shot(3));
        assert_eq!(held(&mut state, LATELY), Some(3));
        state.newest(shot(4));
        state.put_back(shot(3));
        assert_eq!(held(&mut state, LATELY), Some(4));
    }
}
