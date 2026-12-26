# Changelog

All notable changes to `nsh-scanner` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/) as Cargo applies it before 1.0: a
change of the minor version (`0.1` → `0.2`) may break, a patch release does not.

## [Unreleased]

## [0.4.0] - 2026-12-26

### Added

- The headless camera's `device` method accepts `back: false` to simulate a
  device without a back camera.
- Desktop camera scanning on macOS, Linux, and Windows via `nsh-camera-kit`.
- Optional Code 39 Full ASCII decoding via `ScannerView.code39Extended` or Rust's
  `DecoderOptions::with_code39_extended(true)`. Standard Code 39 remains the default
  ([#18](https://github.com/DOHEX/nsh-scanner/issues/18)).

### Changed

- Replaced the crate's built-in Android (`android/`, `src/android.rs`) and iOS (`src/ios.rs`) camera backends with `nsh-camera-kit` (`Camera`, `CameraSession`, `CameraView`, `ViewfinderGeometry`, and zero-copy borrowed `Frame` luma planes). See `docs/adr/0023-camera-capture-via-nsh-camera-kit.md`.
- `paused` now freezes the native `CameraView` preview surface directly via `CameraSession::pause()` instead of copying full-frame color buffers and converting YUV to RGBA on every frame.

### Fixed

- A camera switch clears the previous camera's frames for future pauses.
  A stop still leaves the last frame available to pause.
- Returning from the background sends `onReady` again and reports codes
  anew. The camera follows the latest `paused` value after interruptions
  and rapid pause and resume changes.
- A failed start sends a single `onError`.
- Paused results and their layout updates keep one detection per format and
  byte sequence, including in headless tests.
- The demo tries the front camera on devices without a back camera, cancels
  pending results on a camera switch and distinguishes codes by their bytes.
- `onPaused` now requires two scan lines to agree on a linear code, reducing
  false positives and misread UPC-A numbers ([#17](https://github.com/DOHEX/nsh-scanner/issues/17)).

## [0.3.0] - 2026-12-24

### Added

- Each code's `bytes` (a `Uint8Array`; `Vec<u8>` in Rust), as they were
  encoded: binary content (a key, compressed data) and text in any character
  set, which `rawValue` alone does not tell. Exact for QR codes, and for the
  other formats without a declared character set (README, Limits).
- Each code's `gs1`: whether it holds GS1 data (GS1-128, GS1 QR codes, GS1
  Data Matrix).
- Each QR code's `sequence` (`Sequence` in Rust): its place among the codes of
  one content (Structured Append), so their `bytes` can be joined.
- The fake camera's `show` takes `bytes` (a `Uint8Array` or an array of
  numbers; the UTF-8 of `rawValue` when left out), `gs1` and `sequence`.

### Changed

- Needs NSH 0.11: `nsh-core`, `nsh-platform-android` and `nsh-platform-ios`
  0.11. An app on NSH 0.10 stays on nsh-scanner 0.2.
- Codes are told apart by their format and `bytes`, not their text: two binary
  codes that read as one text are two codes.
- TS that builds a `DetectedBarcode` itself, such as an app's tests, gives its
  `bytes` and `gs1` too.
- The 2D formats are tried in the same order on every frame: QR codes, Data
  Matrix, Aztec, PDF417.
- QR codes are read by rxing's reader ported from zxing-cpp alone, no longer
  by its older one after it, whose results do not tell a code's bytes. Frames
  without a code read faster (a frame of noise in about half the time); of
  ZXing's 56 test photos of QR codes that read before, one no longer does.

### Fixed

- A GS1-128 code's fields stay apart: the FNC1 that ends a field of varying
  length reads as a GS character (`\u001d`), as in GS1 QR codes and Data
  Matrix, rather than being left out, which ran a batch number into the date
  after it.

## [0.2.0] - 2026-12-17

### Changed

- Needs NSH 0.10: `nsh-core`, `nsh-platform-android` and `nsh-platform-ios`
  0.10. An app on NSH 0.9 stays on nsh-scanner 0.1. Nothing else changes for
  an app: the props, events, error codes and permissions are the same.

## [0.1.1] - 2026-12-16

### Fixed

- On Android the camera features are declared not required, so Google Play no
  longer hides an app using the scanner from devices without a back camera or
  autofocus; `Scanner.available()` still tells whether a device can scan. An
  app that needs a camera can require one (README, Permissions).

## [0.1.0] - 2026-12-16

### Added

- A linear code (EAN, UPC, Code 128 and the like) is reported once two
  frames in a row read it, a 2D code at once as before: wood grain and other
  stripes that read as a short code for a frame no longer show up as codes.
- Cargo features for the formats: `qr` (on by default), `linear` and `2d`. An
  app that reads only QR codes no longer links the other decoders, about
  550 KB less. A format whose feature is off reads nothing, and the decoder
  logs a warning naming the feature; `BarcodeFormat::is_enabled()` and
  `BarcodeFormat::feature()` tell it in Rust.
- `ScannerView` on iOS (15+): AVFoundation's back or front wide-angle camera,
  with the same props, events and error codes as on Android, and
  `Scanner.available()`, `access()` and `requestAccess()` answering from
  `AVCaptureDevice`. The crate adds `NSCameraUsageDescription` to the app's
  `Info.plist`; without it the view reports `ERR_PERMISSION_UNDECLARED`
  rather than the system ending the app. Not in the simulator, which has no
  camera, nor on Mac Catalyst.
- `ScannerView`: the camera's live view on Android, reading QR codes and the
  other formats `formats` names, with `active`, `paused` and
  `accessibilityLabel`, and the `onReady`, `onScan`, `onPaused`,
  `onPausedLayout` and `onError` events.
  Its children are drawn over the camera, in the points codes are placed in.
- `ScanArea`: the part of a `ScannerView` that is read, measured from its
  layout, with an optional mask outside it (`maskClass`, `maskStyle`).
- `Scanner`: `available()`, `access()` and `requestAccess()` for the camera.
- A fake camera for headless runs (`nsh test`), `"nsh-scanner/camera"`: the
  test shows it codes with `app.fake`, and the view reports them as on a
  device.
- The decoding core for Rust: `Decoder`, `DecoderOptions` (built with
  `with_formats`, `with_effort` and `with_region`), `LumaImage`, `Rotation`,
  `Region`, `DetectedBarcode` and `BarcodeFormat`. A panic of the reader on an
  image finds no codes in it; the decoder reads the next with new readers.
- The error codes of `onError` as Rust constants: `DENIED`, `BUSY`, `FAILED`
  and `UNAVAILABLE`.
- `ScannerView` camera controls: `torch`, `zoom`, `facing` (`"back"` or
  `"front"`, the `CameraFacing` type) and `tapToFocus` (on by default).
  `onReady` now tells what the camera can do: `{ torch, maxZoom }`. The front
  camera's preview is a mirror image, and codes are placed where it shows
  them.
- `ERR_PERMISSION_UNDECLARED` (`nsh_scanner::UNDECLARED`) when the app does
  not declare the camera's permission, and `"undeclared"` from
  `Scanner.access()` then, instead of `EACCES` and `"unavailable"`: a build
  mistake is not the user's refusal.
- `Decoder::try_decode` and `DecodeError`: a panic of the reader as an error,
  rather than an image without codes.
- `ScannerViewEvent` and its variants are `#[non_exhaustive]`, so later
  events and fields do not break Rust listeners.
- A frame that is not read is logged at most once every 10 seconds on Android,
  with how many were not read since.
- If the system makes no decoding thread, the view reports `EIO` instead of
  the app panicking.
- `VIEW_COMPONENT` is no longer public.
- The fake camera's `device` method sets what the camera can do (torch, zoom,
  front camera), and `views` reports each view's `torch`, `zoom`, `facing`
  and `tapToFocus`.
