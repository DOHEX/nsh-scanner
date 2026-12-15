# Changelog

All notable changes to `nsh-scanner` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/) as Cargo applies it before 1.0: a
change of the minor version (`0.1` → `0.2`) may break, a patch release does not.

## [Unreleased]

### Added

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
- The decoding core for Rust: `Decoder`, `DecoderOptions`, `LumaImage`,
  `Rotation`, `Region`, `DetectedBarcode` and `BarcodeFormat`.
