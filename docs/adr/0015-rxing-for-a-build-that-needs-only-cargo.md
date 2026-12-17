# rxing, so an app that adds the scanner needs only Cargo

The crate is a scanner for any NSH app, not only for the app it came from: `nsh add nsh-scanner` has to build on a
developer's machine and in CI as it is, with the Rust toolchain NSH already needs
([0001](0001-platform-camera-with-rust-decoding.md)). So the decoder stays rxing, which is Rust alone, though
zxing-cpp's own Rust crate (`zxing-cpp`, by its maintainer) reads more codes, faster, and tells a code's bytes,
content type and sequence for every format.

Measured ([`bench/`](../../bench/README.md), 1428 codes in zxing-cpp's and ZXing's photo sets), the gap is in a few
places rather than everywhere. On ZXing's sets, those rxing's readers were ported against, the two read 76% and 77% of
the codes in live frames; on zxing-cpp's own regression set 71% and 81%. Most of the difference is Aztec (rxing 47%,
zxing-cpp 98%), fixed on rxing's main branch for 0.10.0, and Data Matrix in zxing-cpp's sets. QR codes, PDF417 and the
linear codes read about as well. Where rxing falls short, the crate works around it
([0012](0012-linear-codes-in-two-frames.md), [0014](0014-bytes-gs1-and-sequence.md)) and sends the fix to rxing, which
serves Rust's other users too. The benchmark also found what the crate still has to guard: short linear codes read in
images without one when a held frame is read thoroughly, a few UPC-A codes misread, extended Code 39 left undecoded.

## Considered Options

- zxing-cpp's crate: its `bundled` feature builds the C++ library with CMake, so every app's machine and CI need
  CMake and a C++ toolchain, and CMake set up with the NDK for Android. Its build script links `stdc++` for every
  target whose name has `linux`, `aarch64-linux-android` too, where the NDK has only `libc++`, and builds its writers
  and zint in, whose size against rxing's QR codes alone (ADR 0010) is unmeasured. A crash in C++ also ends the app,
  where rxing's panics are caught.
- zxing-cpp's static libraries built ahead and shipped in the crate, as the Java is (ADR 0007): one for each Android
  and iOS target and each host headless tests run on, beyond crates.io's 10 MB.
- zxing-cpp as a feature an app turns on, rxing by default: two decoders whose results may differ, and twice the
  combinations to check, for a gap the benchmark puts mostly in one format that rxing has fixed.
- The platforms' decoders (ML Kit, Vision): refused by 0001.

## Consequences

- A fix the crate needs from rxing goes upstream, and the crate's workaround stays until a release of rxing has it.
- `bench/` is run again on each rxing upgrade, and its `README.md` keeps the results.
- This is revisited when the benchmark shows a gap that matters, or when zxing-cpp's crate builds for Android and iOS
  with Cargo alone.
