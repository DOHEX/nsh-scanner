# The formats are Cargo features in three groups, QR codes only by default

Most apps read QR codes only, yet every format's decoder was linked into every app: about 1.3 MB with all of them
against 0.75 MB with QR codes alone (x86_64, LTO, stripped; rxing's share of an arm64 library is close). The
formats are now features: `qr` (on by default), `linear` (EAN, UPC, Code 128/39/93, Codabar, ITF) and `2d` (Aztec,
Data Matrix, PDF417).

The groups are rxing's own: its `oned` feature builds every linear reader at once, so a feature per linear format
could not cut anything. Aztec, Data Matrix and PDF417 are one group rather than three because each would save only
a few hundred KB more, while every feature doubles the combinations to check. Three features are seven
combinations; CI runs clippy on each and the tests on the default and on all of them.

The platform is not a feature: each platform's code is behind `cfg(target_os)`, chosen by the build's target.

## Consequences

- Features add only: `BarcodeFormat` keeps every variant whatever the features, and its names stay valid in
  `formats`. A format whose feature is off reads nothing; `Decoder::new` logs a warning naming the feature, and
  `BarcodeFormat::is_enabled()` tells Rust callers. Refusing such a format with an error would make the same TSX
  fail on one build and work on another, and would turn `Decoder::new` fallible.
- The headless fake camera reads what a device would: codes in a format whose feature is off are not reported.
- An app asking for linear or other 2D formats must turn their features on (`"features": ["linear"]` in
  `nsh.json`); an app that did not would silently read only QR codes but for the warning in the log.
