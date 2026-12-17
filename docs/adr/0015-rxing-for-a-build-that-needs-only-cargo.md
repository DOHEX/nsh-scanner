# rxing, so an app that adds the scanner needs only Cargo

The crate is a scanner for any NSH app, not only for the app it came from: `nsh add nsh-scanner` has to build on a
developer's machine and in CI as it is, with the Rust toolchain NSH already needs
([0001](0001-platform-camera-with-rust-decoding.md)). So the decoder stays rxing, which is Rust alone, though zxing-cpp's own Rust crate (`zxing-cpp`, by its maintainer)
reads more codes, faster, and tells a code's bytes, content type and sequence for every format: its maintainer's
benchmark (zxing-bench, rxing's version unstated) has it read 1150 of the hard QR codes in BoofCV's set in 5.7 s where
rxing reads 980 in 29 s, and none in 25 images without a code where rxing reads 8. Where rxing falls short, the crate
works around it ([0012](0012-linear-codes-in-two-frames.md), [0014](0014-bytes-gs1-and-sequence.md)) and sends the
fix to rxing, which serves Rust's other users too.

## Considered Options

- zxing-cpp's crate: its `bundled` feature builds the C++ library with CMake, so every app's machine and CI need
  CMake and a C++ toolchain, and CMake set up with the NDK for Android. Its build script links `stdc++` for every
  target whose name has `linux`, `aarch64-linux-android` too, where the NDK has only `libc++`, and builds its writers
  and zint in, whose size against rxing's QR codes alone (ADR 0010) is unmeasured. A crash in C++ also ends the app,
  where rxing's panics are caught.
- zxing-cpp's static libraries built ahead and shipped in the crate, as the Java is (ADR 0007): one for each Android
  and iOS target and each host headless tests run on, beyond crates.io's 10 MB.
- zxing-cpp as a feature an app turns on, rxing by default: two decoders whose results may differ, and twice the
  combinations to check. Worth it only if measurement shows rxing missing codes apps meet; the benchmark
  (`examples/bench.rs`) is to tell, format by format, on photos taken with phones.
- The platforms' decoders (ML Kit, Vision): refused by 0001.

## Consequences

- A fix the crate needs from rxing goes upstream, and the crate's workaround stays until a release of rxing has it.
- This is revisited when the benchmark shows a gap that matters, or when zxing-cpp's crate builds for Android and iOS
  with Cargo alone.
