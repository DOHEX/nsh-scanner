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

const GONE: Duration = Duration::from_secs(1);

const LATELY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Config {
    pub(crate) formats: Vec<BarcodeFormat>,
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

struct Shot {
    picture: Picture,
    rotation: Rotation,
    fill: Fill,
    region: Region,
}

struct Frame {
    pixels: Vec<u8>,
    window: Window,
    shot: Shot,
    session: u64,
}

enum Job {
    Read(Frame),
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

#[derive(Debug, PartialEq)]
pub(crate) enum Report<'a> {
    Scan(Vec<DetectedBarcode>),
    Still {
        pause: u64,
        rgba: &'a [u8],
        width: u32,
        height: u32,
    },
    Held(Vec<DetectedBarcode>),
    HeldLayout(Vec<DetectedBarcode>),
}

#[derive(Default)]
struct State {
    config: Config,
    config_version: u64,
    pending: Option<Job>,
    spare: Vec<Vec<u8>>,
    spare_pictures: Vec<Picture>,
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
        if self.last.is_none() && self.last_read.is_none() {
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

    pub(crate) fn reset(&self) {
        let mut state = self.shared.state();
        state.session += 1;
        state.drop_read();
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
            None => {
                state.spare.push(pixels);
                state.newest(shot);
            }
        }
        true
    }
}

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

fn placed(codes: Vec<DetectedBarcode>, fill: Fill) -> Vec<DetectedBarcode> {
    codes
        .into_iter()
        .map(|code| code.placed(|point| fill.to_view(point)))
        .collect()
}

#[derive(Default)]
struct Reader(Option<((u64, Effort), Decoder)>);

impl Reader {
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
        decoder.decode_window(pixels, window)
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

    #[derive(Debug, PartialEq)]
    enum Told {
        Scan(Vec<DetectedBarcode>),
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

        feeder.view_changed(Rotation::Upright, (240.0, 240.0));
        let Told::HeldLayout(upright) = next() else {
            panic!("placed anew");
        };
        near(&upright, &read(Rotation::Upright));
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
        feeder.view_changed(Rotation::Clockwise90, (240.0, 240.0));
        let Told::HeldLayout(turned) = next() else {
            panic!("placed anew");
        };
        near(&turned, &mirror(read(Rotation::Clockwise90)));
        pipeline.pause(false);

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
        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        let codes = told(&rx).unwrap();
        assert_eq!(values(&codes), [text.as_str()]);
        let halved: Vec<Point> = alone[0]
            .points
            .iter()
            .map(|p| Point::new(p.x / 2.0, p.y / 2.0))
            .collect();
        assert_eq!(codes[0].points, halved);

        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
        pipeline.reset();
        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        assert_eq!(values(&told(&rx).unwrap()), [text.as_str()]);

        pipeline.reset();
        pipeline.configure(Config {
            scan_area: Region::new(0.0, 0.0, 0.1, 0.1),
            ..Config::default()
        });
        assert!(feeder.offer(&image, None, (120.0, 120.0), false));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());

        drop(pipeline);
        assert!(!feeder.offer(&image, None, (120.0, 120.0), false));
    }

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
        pipeline.reset();
        pipeline.pause(true);
        holds();
        pipeline.pause(false);
        pipeline.pause(true);
        holds();
        pipeline.pause(false);
        pipeline.pause(true);
        pipeline.reset();
        pipeline.reset();
        holds();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
    }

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
        state.read_in(shot(1), read);
        assert_eq!(held(&mut state, LATELY * 2), Some(1));

        state.put_back(shot(3));
        assert_eq!(held(&mut state, LATELY), Some(3));
        state.newest(shot(4));
        state.put_back(shot(3));
        assert_eq!(held(&mut state, LATELY), Some(4));
    }
}
