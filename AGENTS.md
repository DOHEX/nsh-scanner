# AGENTS.md

Notes for coding agents working in this repository. The [README](README.md) is the user documentation; read it
for the API and its behavior.

## What this is

`nsh-scanner` is an [nshm](https://nsh.dev/docs/nshm.md), a Rust crate that adds live QR code and barcode scanning
to Native Shell (NSH) apps. TSX gets a `ScannerView` (the camera's preview, with the app's views over it), a
`ScanArea` (the part of the view that is read) and a `Scanner` module (camera availability and permission).
Decoding is [rxing](https://crates.io/crates/rxing) in Rust, the same on every platform. The library draws nothing
itself: masks, frames and highlights are the app's views.

Platforms: Android (Camera2, API 26+). iOS is planned. Desktop and web report the feature as unavailable. Under
`nsh test` a fake camera stands in (`src/fake.rs`).

## Read first

- **`.agents/skills/nsh/SKILL.md`** and the references it points to, before changing any code: NSH's components,
  reactivity, Rust and TSX conventions and tooling. For screens, layout, styling or motion (the demo app), also read
  **`.agents/skills/nsh-design-guides/SKILL.md`**. The skills come from `longbridge/nsh`, pinned in
  `skills-lock.json`; don't edit them here. (`.claude/skills` is a symlink to `.agents/skills`.)
- **`docs/adr/`** before calling a design choice an oversight or changing one. Many limits are deliberate, for
  example ADR 0004: TSX can set only what the product decides. A change to a recorded decision gets a new ADR.

## Layout

| Path | |
|---|---|
| `src/lib.rs` | Crate root and docs; the public API |
| `src/view.rs`, `src/module.rs`, `src/wire.rs` | `ScannerView`/`ScanArea` components, the `Scanner` module, what crosses to TSX |
| `src/decode.rs`, `src/format.rs`, `src/image.rs`, `src/geometry.rs` | The decoder over rxing, formats (feature-gated), images, regions and points |
| `src/pipeline.rs`, `src/picture.rs`, `src/throttle.rs` | Frames to new codes, the held frame of a pause, rate-limited per-frame logging |
| `src/android.rs`, `android/java/` | Android camera: Rust side and the Java classes (JNI) |
| `android/nsh-scanner.jar` | The committed build of `android/java` (ADR 0007) |
| `src/fake.rs` | Fake camera for headless `nsh test` |
| `tests/` | Integration tests; `tests/fixtures/` holds images (zxing ones under its NOTICE) |
| `examples/scan-demo/` | A complete TSX app using the crate, with its own `nsh test` tests |
| `examples/bench.rs` | Decoder benchmark (needs `--features linear`) |
| `docs/adr/` | Architecture decision records |

## Commands

Run before pushing, as CI does (`.github/workflows/ci.yml`):

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --locked --all-features
cargo package --locked
```

The formats are Cargo features (`qr` by default, `linear`, `2d`; ADR 0010). Code must build with any set of them,
none included. CI runs clippy for each:

```sh
for f in "" qr linear 2d qr,linear qr,2d linear,2d; do
  cargo clippy --all-targets --locked --no-default-features --features "$f" -- -D warnings
done
```

Android code (`#[cfg(target_os = "android")]`) is only compiled for that target. Clippy works without an NDK:

```sh
rustup target add aarch64-linux-android
cargo clippy --target aarch64-linux-android --locked -- -D warnings
cargo clippy --target aarch64-linux-android --locked --all-features -- -D warnings
```

- After changing `android/java`, run `android/build.sh` and commit the jar with the sources; `android/build.sh
  --check` verifies they match. It needs the JDK in `android/.java-version` and the Android SDK's API 35 platform.
- `android/test/run.sh` runs the camera tests on an emulator (CI only, in practice).
- In `examples/scan-demo`: `nsh check`, `nsh build`, `nsh test`. These need the `nsh` CLI (0.9); without it, leave
  them to CI.
- The minimum Rust is 1.97 (`rust-version`, `nsh-core` 0.9's); CI checks it.

## Conventions

- Keep the README, the crate docs and `CHANGELOG.md` (under `[Unreleased]`) in step with any user-visible change.
- Public enums and events may grow: keep them `#[non_exhaustive]`, and keep error codes stable (they are API).
- The crate's `include` list in `Cargo.toml` decides what is published; tests, fixtures, the demo and the skills are
  the repository's alone.

## Git

- Commits are authored and committed as `DOHEX <dohex@outlook.com>`. Set `git config user.name` and `user.email`
  in a fresh clone.
- An agent's commits keep its `Co-Authored-By:` trailer, and carry no session-link trailer (such as
  `Claude-Session:`).
- Work goes through a pull request so CI runs; the maintainer merges it. Only trivial fixes and docs go straight to
  `main`.
- Commit messages follow Conventional Commits (`feat:`, `fix:`, `chore:`, `docs:`), in English.
