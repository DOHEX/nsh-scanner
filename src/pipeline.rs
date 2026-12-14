//! A camera's frames to the codes that came into view.
//!
//! The camera's thread offers each frame ([`Feeder::offer`]): it is cut to
//! the scan area and stood upright as it is copied, and replaces a frame
//! the decoder has not read yet. One decoding thread reads the newest
//! frame, so a slow decode costs frames, never latency. A code still in
//! view is not told again ([`Seen`]); each start of the camera
//! ([`Pipeline::reset`]) tells every code anew.

use std::{
    collections::HashMap,
    panic::{self, AssertUnwindSafe},
    sync::{Arc, Condvar, Mutex, MutexGuard, Weak},
    thread,
    time::{Duration, Instant},
};

use crate::{
    decode::{Decoder, DecoderOptions, DetectedBarcode},
    format::BarcodeFormat,
    geometry::{Fill, Region, Window},
    image::LumaImage,
};

/// How long a code must be out of view to be told again when it comes
/// back.
const GONE: Duration = Duration::from_secs(1);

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

/// A frame waiting for the decoder: its window's pixels, upright.
struct Frame {
    pixels: Vec<u8>,
    window: Window,
    /// How the frame fills the view the codes are placed in.
    fill: Fill,
    /// The start of the camera it was taken in.
    session: u64,
}

struct State {
    config: Config,
    /// Changes with `config`: the decoder is made again.
    config_version: u64,
    /// The newest frame, not read yet.
    pending: Option<Frame>,
    /// Buffers of frames read, for the next ones.
    spare: Vec<Vec<u8>>,
    /// Changes with each start of the camera.
    session: u64,
    /// The view went: no more frames, no more codes.
    stopped: bool,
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
    /// came into view, placed in the view's points, on its own thread.
    pub(crate) fn start(tell: impl Fn(Vec<DetectedBarcode>) + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                config: Config::default(),
                config_version: 0,
                pending: None,
                spare: Vec::new(),
                session: 0,
                stopped: false,
            }),
            wake: Condvar::new(),
        });
        let decoding = shared.clone();
        thread::Builder::new()
            .name("nsh-scanner".into())
            .spawn(move || decode_frames(&decoding, tell))
            .expect("the scanner's decoding thread starts");
        Self { shared }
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
            state.pending = None;
        }
    }

    /// The camera started or stopped: a frame not read yet, and the codes
    /// of one being read, are dropped, and every code is new again.
    pub(crate) fn reset(&self) {
        let mut state = self.shared.state();
        state.session += 1;
        state.pending = None;
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.stopped = true;
        state.pending = None;
        // The thread ends after the frame it reads, telling nothing.
        self.shared.wake.notify_all();
    }
}

/// Where the camera's thread offers frames; it holds the pipeline only
/// while it offers one.
#[derive(Clone)]
pub(crate) struct Feeder(Weak<Shared>);

impl Feeder {
    /// Offers `image`, a frame shown filling a view of `view` points: its
    /// scan area, upright, is what the decoder reads next. A view not laid
    /// out yet reads nothing. False once the pipeline stopped.
    pub(crate) fn offer(&self, image: &LumaImage<'_>, view: (f32, f32)) -> bool {
        let Some(shared) = self.0.upgrade() else {
            return false;
        };
        let (scan_area, session, mut pixels) = {
            let mut state = shared.state();
            if state.stopped {
                return false;
            }
            if state.config.formats.is_empty() {
                return true;
            }
            let pixels = state.spare.pop().unwrap_or_default();
            (state.config.scan_area, state.session, pixels)
        };
        let Some(fill) = Fill::new(image.upright_size(), view) else {
            return true;
        };
        let Some(window) = Window::of(image, fill.region(scan_area)) else {
            return true;
        };
        // Copied unlocked: the decoder takes the frame before while this
        // one is cut.
        window.copy(image, &mut pixels);
        let mut state = shared.state();
        if state.stopped {
            return false;
        }
        if state.session != session || state.config.scan_area != scan_area {
            state.spare.push(pixels);
            return true;
        }
        let frame = Frame {
            pixels,
            window,
            fill,
            session,
        };
        if let Some(unread) = state.pending.replace(frame) {
            state.spare.push(unread.pixels);
        }
        shared.wake.notify_one();
        true
    }
}

/// The decoding thread: the newest frame, again and again, until the
/// pipeline stops.
fn decode_frames(shared: &Shared, tell: impl Fn(Vec<DetectedBarcode>)) {
    let mut decoder: Option<(u64, Decoder)> = None;
    let mut seen = Seen::default();
    loop {
        let (mut frame, formats, version) = {
            let mut state = shared.state();
            loop {
                if state.stopped {
                    return;
                }
                if let Some(frame) = state.pending.take() {
                    break (frame, state.config.formats.clone(), state.config_version);
                }
                state = shared.wake.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        };
        let reader = match &mut decoder {
            Some((made_for, reader)) if *made_for == version => reader,
            _ => {
                let options = DecoderOptions {
                    formats,
                    ..DecoderOptions::default()
                };
                &mut decoder.insert((version, Decoder::new(options))).1
            }
        };
        // The reader is a port of Java's and may panic on a frame it did
        // not expect: that frame is lost, and a new reader reads the next.
        let codes = match panic::catch_unwind(AssertUnwindSafe(|| {
            reader.decode_window(&mut frame.pixels, frame.window)
        })) {
            Ok(codes) => codes,
            Err(_) => {
                log::error!("nsh-scanner: the decoder panicked on a frame; it starts over");
                decoder = None;
                Vec::new()
            }
        };
        let fresh = seen.fresh(frame.session, codes, Instant::now());
        {
            let mut state = shared.state();
            state.spare.push(frame.pixels);
            if state.stopped {
                return;
            }
            // The camera stopped or started again while this frame was read.
            if state.session != frame.session {
                continue;
            }
        }
        if !fresh.is_empty() {
            let fill = frame.fill;
            tell(
                fresh
                    .into_iter()
                    .map(|code| code.placed(|point| fill.to_view(point)))
                    .collect(),
            );
        }
    }
}

/// The codes in view, by when each was last read.
#[derive(Default)]
struct Seen {
    session: u64,
    last: HashMap<(BarcodeFormat, String), Instant>,
}

impl Seen {
    /// Of `codes`, read at `now`, those not in view the moment before:
    /// unread for [`GONE`] or more, or not read since the camera started.
    fn fresh(
        &mut self,
        session: u64,
        codes: Vec<DetectedBarcode>,
        now: Instant,
    ) -> Vec<DetectedBarcode> {
        if session != self.session {
            self.session = session;
            self.last.clear();
        }
        self.last.retain(|_, at| now.duration_since(*at) < GONE);
        codes
            .into_iter()
            .filter(|code| {
                self.last
                    .insert((code.format, code.raw_value.clone()), now)
                    .is_none()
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
        let mut ean = code("a");
        ean.format = BarcodeFormat::Ean13;
        assert_eq!(values(&seen.fresh(0, vec![ean], at(2700))), ["a"]);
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

    #[test]
    fn frames_tell_the_codes_that_came_into_view_placed_in_the_view() {
        let (photo, text) = photo();
        let image = LumaImage::new(photo.as_raw(), 240, 240).unwrap();
        let alone = crate::decode::Decoder::new(DecoderOptions::default()).decode(&image);
        assert_eq!(alone.len(), 1);

        let (tx, rx) = mpsc::channel();
        let pipeline = Pipeline::start(move |codes| tx.send(codes).unwrap());
        let feeder = pipeline.feeder();
        // A view half the frame's size: points are half its pixels.
        assert!(feeder.offer(&image, (120.0, 120.0)));
        let codes = told(&rx).unwrap();
        assert_eq!(values(&codes), [text.as_str()]);
        let halved: Vec<Point> = alone[0]
            .points
            .iter()
            .map(|p| Point::new(p.x / 2.0, p.y / 2.0))
            .collect();
        assert_eq!(codes[0].points, halved);

        // Still in view: not told again, until the camera starts again.
        assert!(feeder.offer(&image, (120.0, 120.0)));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
        pipeline.reset();
        assert!(feeder.offer(&image, (120.0, 120.0)));
        assert_eq!(values(&told(&rx).unwrap()), [text.as_str()]);

        // A scan area beside the code reads nothing.
        pipeline.reset();
        pipeline.configure(Config {
            scan_area: Region::new(0.0, 0.0, 0.1, 0.1),
            ..Config::default()
        });
        assert!(feeder.offer(&image, (120.0, 120.0)));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());

        // Once stopped, offers are refused.
        drop(pipeline);
        assert!(!feeder.offer(&image, (120.0, 120.0)));
    }
}
