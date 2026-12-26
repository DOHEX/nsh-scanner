use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, MutexGuard, Weak},
    thread,
    time::{Duration, Instant},
};

use nsh_camera_kit::{CameraViewFit, Frame as CameraFrame, FrameRect, ViewfinderGeometry};

use crate::{
    decode::{Decoder, DecoderOptions, DetectedBarcode, Effort, distinct_codes},
    format::BarcodeFormat,
    geometry::{Region, Window, project_scan_area, project_upright_point, turned},
    image::{LumaImage, Rotation},
};

const GONE: Duration = Duration::from_secs(1);

const LATELY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Config {
    pub(crate) formats: Vec<BarcodeFormat>,
    pub(crate) code39_extended: bool,
    pub(crate) scan_area: Region,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            formats: vec![BarcodeFormat::QrCode],
            code39_extended: false,
            scan_area: Region::WHOLE,
        }
    }
}

struct Shot {
    pixels: Vec<u8>,
    window: Window,
    stored: (u32, u32),
    rotation: Rotation,
    geometry: ViewfinderGeometry,
    session: u64,
}

enum Job {
    Read(Shot),
    Hold { shot: Option<Shot>, pause: u64 },
    Place,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    rotation: Rotation,
    view: (f32, f32),
}

struct HeldCodes {
    codes: Vec<DetectedBarcode>,
    stored: (u32, u32),
    rotation: Rotation,
    mirrored: bool,
    told: Shown,
}

impl HeldCodes {
    fn placed(&self, shown: Shown) -> Option<Vec<DetectedBarcode>> {
        let geometry = ViewfinderGeometry::new(
            f64::from(shown.view.0),
            f64::from(shown.view.1),
            self.stored.0,
            self.stored.1,
            shown.rotation.to_kit(),
            CameraViewFit::Cover,
            self.mirrored,
        )
        .ok()?;
        let place = |point| {
            let upright = turned(point, self.stored, self.rotation, shown.rotation);
            project_upright_point(&geometry, upright)
        };
        Some(
            self.codes
                .iter()
                .map(|code| code.clone().placed(place))
                .collect(),
        )
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Report {
    Scan(Vec<DetectedBarcode>),
    Held(Vec<DetectedBarcode>),
    HeldLayout(Vec<DetectedBarcode>),
}

#[derive(Default)]
struct State {
    config: Config,
    config_version: u64,
    pending: Option<Job>,
    spare: Vec<Vec<u8>>,
    spare_luma: Vec<Vec<u8>>,
    device_id: String,
    device_since: u64,
    last_read: Option<(Shot, Instant)>,
    last: Option<Shot>,
    session: u64,
    paused: bool,
    pauses: u64,
    shown: Option<Shown>,
    held_codes: Option<HeldCodes>,
    stopped: bool,
}

impl State {
    fn recycle(&mut self, shot: Shot) {
        self.spare.push(shot.pixels);
    }

    fn drop_pending(&mut self) {
        match self.pending.take() {
            Some(Job::Read(frame)) => self.recycle(frame),
            Some(Job::Hold {
                shot: Some(shot), ..
            }) => self.put_back(shot),
            Some(Job::Hold { shot: None, .. } | Job::Place) | None => {}
        }
    }

    fn drop_read(&mut self) {
        if matches!(self.pending, Some(Job::Read(_))) {
            self.drop_pending();
        }
    }

    fn forget_shots(&mut self) {
        if let Some((shot, _)) = self.last_read.take() {
            self.recycle(shot);
        }
        if let Some(shot) = self.last.take() {
            self.recycle(shot);
        }
    }

    fn read_in(&mut self, shot: Shot, now: Instant) {
        self.forget_shots();
        self.last_read = Some((shot, now));
    }

    fn newest(&mut self, shot: Shot) {
        if let Some(old) = self.last.replace(shot) {
            self.recycle(old);
        }
    }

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

    fn put_back(&mut self, shot: Shot) {
        if shot.session >= self.device_since && self.last.is_none() && self.last_read.is_none() {
            self.last = Some(shot);
        } else {
            self.recycle(shot);
        }
    }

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
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(crate) struct Pipeline {
    shared: Arc<Shared>,
}

impl Pipeline {
    pub(crate) fn start(tell: impl Fn(Report) + Send + 'static) -> std::io::Result<Self> {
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

    pub(crate) fn feeder(&self) -> Feeder {
        Feeder(Arc::downgrade(&self.shared))
    }

    pub(crate) fn configure(&self, config: Config) {
        let mut state = self.shared.state();
        if state.config != config {
            state.config = config;
            state.config_version += 1;
            state.drop_read();
        }
    }

    pub(crate) fn reset(&self, device_id: Option<&str>) {
        let mut state = self.shared.state();
        state.session += 1;
        state.drop_read();
        if let Some(id) = device_id
            && state.device_id != id
        {
            state.forget_shots();
            state.device_since = state.session;
            id.clone_into(&mut state.device_id);
        }
    }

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
        self.shared.wake.notify_all();
    }
}

#[derive(Clone)]
pub(crate) struct Feeder(Weak<Shared>);

impl Feeder {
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
        if state.held_codes.is_some() && state.pending.is_none() {
            state.pending = Some(Job::Place);
            shared.wake.notify_one();
        }
    }

    pub(crate) fn offer_camera_frame(
        &self,
        frame: &CameraFrame<'_>,
        view: (f32, f32),
        mirrored: bool,
    ) -> bool {
        let rotation = Rotation::from_kit(frame.rotation());
        let Some(shared) = self.0.upgrade() else {
            return false;
        };
        if let Some(plane) = frame.luma_plane()
            && plane.pixel_stride() == 1
            && let Ok(image) = LumaImage::with_row_stride(
                plane.data(),
                frame.width(),
                frame.height(),
                plane.row_stride(),
            )
        {
            return self.offer(&image.rotated(rotation), view, mirrored);
        }
        let mut scratch = shared.state().spare_luma.pop().unwrap_or_default();
        let needed = (frame.width() as usize).saturating_mul(frame.height() as usize);
        scratch.resize(needed, 0);
        let rect = FrameRect::new(0, 0, frame.width(), frame.height());
        let keep_going = if frame.crop_luma_into(rect, &mut scratch).is_ok()
            && let Ok(image) = LumaImage::new(&scratch, frame.width(), frame.height())
        {
            self.offer(&image.rotated(rotation), view, mirrored)
        } else {
            true
        };
        shared.state().spare_luma.push(scratch);
        keep_going
    }

    pub(crate) fn offer(&self, image: &LumaImage<'_>, view: (f32, f32), mirrored: bool) -> bool {
        let Some(shared) = self.0.upgrade() else {
            return false;
        };
        let Ok(geometry) = ViewfinderGeometry::new(
            f64::from(view.0),
            f64::from(view.1),
            image.width(),
            image.height(),
            image.rotation().to_kit(),
            CameraViewFit::Cover,
            mirrored,
        ) else {
            return true;
        };
        let (scan_area, reads, session, mut pixels) = {
            let mut state = shared.state();
            if state.stopped {
                return false;
            }
            if state.paused {
                return true;
            }
            let reads = !state.config.formats.is_empty();
            if !reads {
                return true;
            }
            let pixels = state.spare.pop().unwrap_or_default();
            (state.config.scan_area, reads, state.session, pixels)
        };
        let region = project_scan_area(&geometry, scan_area);
        let Some(window) = Window::of(image, region).filter(|_| reads) else {
            shared.state().spare.push(pixels);
            return true;
        };
        window.copy(image, &mut pixels);
        let shot = Shot {
            session,
            pixels,
            window,
            stored: (image.width(), image.height()),
            rotation: image.rotation(),
            geometry,
        };
        let mut state = shared.state();
        if state.stopped {
            return false;
        }
        if state.session != session || state.config.scan_area != scan_area {
            state.recycle(shot);
            return true;
        }
        state.drop_pending();
        state.pending = Some(Job::Read(shot));
        shared.wake.notify_one();
        true
    }
}

fn decode_frames(shared: &Shared, tell: impl Fn(Report)) {
    let mut decoder = Reader::default();
    let mut seen = Seen::default();
    let mut work = Vec::new();
    loop {
        let (job, config, version) = {
            let mut state = shared.state();
            loop {
                if state.stopped {
                    return;
                }
                if let Some(job) = state.pending.take() {
                    break (job, state.config.clone(), state.config_version);
                }
                state = shared.wake.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        };
        match job {
            Job::Read(frame) => {
                work.clear();
                work.extend_from_slice(&frame.pixels);
                let codes = decoder.read((version, Effort::Fast), config, &mut work, frame.window);
                let now = Instant::now();
                let read_in = !codes.is_empty();
                let fresh = seen.fresh(frame.session, codes, now);
                let geometry = frame.geometry;
                {
                    let mut state = shared.state();
                    if state.stopped {
                        return;
                    }
                    if state.session != frame.session {
                        state.recycle(frame);
                        continue;
                    }
                    if read_in {
                        state.read_in(frame, now);
                    } else {
                        state.newest(frame);
                    }
                }
                if !fresh.is_empty() {
                    tell(Report::Scan(placed(fresh, geometry)));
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
                if !shared.state().holds(pause) {
                    shared.state().put_back(shot);
                    continue;
                }
                work.clear();
                work.extend_from_slice(&shot.pixels);
                let codes = distinct_codes(decoder.read(
                    (version, Effort::Thorough),
                    config,
                    &mut work,
                    shot.window,
                ));
                let geometry = shot.geometry;
                let read_as = Shown {
                    rotation: shot.rotation,
                    view: (geometry.view_width as f32, geometry.view_height as f32),
                };
                let stored = shot.stored;
                let current = {
                    let mut state = shared.state();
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
                            mirrored: geometry.mirrored,
                            told: read_as,
                        });
                        if state.shown.is_some_and(|shown| shown != read_as)
                            && state.pending.is_none()
                        {
                            state.pending = Some(Job::Place);
                        }
                    }
                    current
                };
                if current {
                    tell(Report::Held(placed(codes, geometry)));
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

fn placed(codes: Vec<DetectedBarcode>, geometry: ViewfinderGeometry) -> Vec<DetectedBarcode> {
    codes
        .into_iter()
        .map(|code| code.placed(|point| project_upright_point(&geometry, point)))
        .collect()
}

#[derive(Default)]
struct Reader(Option<((u64, Effort), Decoder)>);

impl Reader {
    fn read(
        &mut self,
        made: (u64, Effort),
        config: Config,
        pixels: &mut [u8],
        window: Window,
    ) -> Vec<DetectedBarcode> {
        let decoder = match &mut self.0 {
            Some((made_with, decoder)) if *made_with == made => decoder,
            _ => {
                let options = DecoderOptions {
                    formats: config.formats,
                    code39_extended: config.code39_extended,
                    effort: made.1,
                    ..DecoderOptions::default()
                };
                &mut self.0.insert((made, Decoder::new(options))).1
            }
        };
        decoder.decode_frame(pixels, window)
    }
}

#[derive(Default)]
struct Seen {
    session: u64,
    last: HashMap<(BarcodeFormat, Vec<u8>), Instant>,
    candidates: HashSet<(BarcodeFormat, Vec<u8>)>,
}

impl Seen {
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
                let key = code.key();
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
    #[cfg(feature = "qr")]
    use std::sync::mpsc;

    use super::*;
    #[cfg(feature = "qr")]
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
        assert!(seen.fresh(0, vec![code("a")], at(500)).is_empty());
        assert!(seen.fresh(0, vec![code("a")], at(1400)).is_empty());
        assert_eq!(
            values(&seen.fresh(0, vec![code("a"), code("b")], at(1500))),
            ["b"]
        );
        assert_eq!(values(&seen.fresh(0, vec![code("a")], at(2600))), ["a"]);
        let ean = linear("a");
        assert!(seen.fresh(0, vec![ean.clone()], at(2700)).is_empty());
        assert_eq!(values(&seen.fresh(0, vec![ean], at(2733))), ["a"]);
    }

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
        assert!(seen.fresh(0, vec![linear("1234")], at(0)).is_empty());
        assert!(seen.fresh(0, vec![], at(1)).is_empty());
        assert!(seen.fresh(0, vec![linear("1234")], at(2)).is_empty());
        assert!(seen.fresh(0, vec![linear("9876")], at(3)).is_empty());
        assert_eq!(
            values(&seen.fresh(0, vec![linear("9876"), code("q")], at(4))),
            ["9876", "q"]
        );
        assert!(seen.fresh(0, vec![linear("9876")], at(5)).is_empty());
        assert!(seen.fresh(0, vec![], at(6)).is_empty());
        assert!(seen.fresh(0, vec![linear("9876")], at(7)).is_empty());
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

    #[cfg(feature = "qr")]
    fn photo() -> (image::GrayImage, String) {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zxing/qrcode-5");
        (
            image::open(dir.join("01.png")).unwrap().to_luma8(),
            std::fs::read_to_string(dir.join("01.txt")).unwrap(),
        )
    }

    #[cfg(feature = "qr")]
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

    #[cfg(feature = "qr")]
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
        let pipeline = Pipeline::start(move |report| tx.send(report).unwrap()).unwrap();
        let feeder = pipeline.feeder();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let quiet = || assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());

        feeder.view_changed(Rotation::Clockwise90, (240.0, 240.0));
        assert!(feeder.offer(&image.rotated(Rotation::Clockwise90), (240.0, 240.0), false));
        let Report::Scan(scanned) = next() else {
            panic!("a scan first");
        };
        assert_eq!(values(&scanned), [text.as_str()]);
        pipeline.pause(true);
        let Report::Held(held) = next() else {
            panic!("the codes held");
        };
        near(&held, &read(Rotation::Clockwise90));
        feeder.view_changed(Rotation::Clockwise90, (240.0, 240.0));
        quiet();

        feeder.view_changed(Rotation::Upright, (240.0, 240.0));
        let Report::HeldLayout(upright) = next() else {
            panic!("placed anew");
        };
        near(&upright, &read(Rotation::Upright));
        feeder.view_changed(Rotation::Upright, (120.0, 240.0));
        let Report::HeldLayout(narrow) = next() else {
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

    #[cfg(feature = "qr")]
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
        let pipeline = Pipeline::start(move |report| tx.send(report).unwrap()).unwrap();
        let feeder = pipeline.feeder();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();

        feeder.view_changed(Rotation::Upright, (240.0, 240.0));
        assert!(feeder.offer(&image, (240.0, 240.0), true));
        let Report::Scan(scanned) = next() else {
            panic!("a scan first");
        };
        assert_eq!(values(&scanned), [text.as_str()]);
        near(&scanned, &mirror(read(Rotation::Upright)));

        pipeline.pause(true);
        let Report::Held(held) = next() else {
            panic!("the codes held");
        };
        near(&held, &mirror(read(Rotation::Upright)));
        feeder.view_changed(Rotation::Clockwise90, (240.0, 240.0));
        let Report::HeldLayout(turned_codes) = next() else {
            panic!("placed anew");
        };
        near(&turned_codes, &mirror(read(Rotation::Clockwise90)));
    }
}
