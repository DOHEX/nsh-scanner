# AGENTS.md

`nsh-scanner` is an [nshm](https://nsh.dev/docs/nshm.md): a Rust crate that gives Native Shell (NSH) apps a live
camera `ScannerView`, a `ScanArea` for the part read, and a `Scanner` module for camera access. Codes are decoded in
Rust with rxing. The library draws nothing over the camera. The cameras are Android's Camera2 and iOS's AVFoundation (ADR 0011);
headless `nsh test` uses a fake camera. The [README](README.md) documents the API.

## Before changing code

- Read the `nsh` skill (`.agents/skills/nsh`) for NSH's conventions; for UI work in the demo, also
  `nsh-design-guides`. Those two are pinned in `skills-lock.json` and are not edited here; `delete-comment` is this
  repository's own.
- Check `docs/adr/` before changing or "fixing" a design choice. Many limits are deliberate (e.g. ADR 0004: TSX
  sets only what the product decides). A changed decision gets a new ADR.

## Layout

- `src/`: the crate. `view.rs` and `module.rs` are the TSX surface, `decode.rs` and `format.rs` the decoder,
  `pipeline.rs` frames to codes, `android.rs` and `ios.rs` the cameras (`orientation.rs` the iOS turns, tested on
  every host), `fake.rs` the headless camera.
- `android/java/`: the camera's Java classes; `android/AndroidManifest.xml`: the camera features the app's manifest
  gets; `android/nsh-scanner.aar` is their committed build (ADR 0007, 0013).
- `tests/`, `tests/fixtures/`: integration tests and images. `examples/scan-demo/`: a complete TSX app.
- `bench/`: how many codes the decoder reads in photo sets, beside zxing-cpp (ADR 0015); its own crate, outside CI.

## Commands

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --locked --all-features
```

- The formats are features (`qr` default, `linear`, `2d`; ADR 0010). Code must build with any set of them, none
  included: CI runs clippy with `--no-default-features --features "$f"` for each combination.
- Android-only code: `cargo clippy --target aarch64-linux-android --locked [--all-features] -- -D warnings`
  (`rustup target add aarch64-linux-android`; no NDK needed for clippy).
- iOS-only code: `cargo clippy --target aarch64-apple-ios --locked -- -D warnings` (and `aarch64-apple-ios-sim`), on
  a Mac with Xcode; CI's iOS job runs both.
- After changing `android/java` or `android/AndroidManifest.xml`, run `android/build.sh` and commit the AAR with them
  (`--check` verifies).
- Demo: `nsh check`, `nsh build`, `nsh test` in `examples/scan-demo` (needs the `nsh` CLI `mise.toml` pins:
  `mise install`; CI installs the same). An NSH upgrade moves it there, with `nsh-core`.

## Conventions

- The code has no comments (ADR 0016): names and tests say what it does, an ADR says why, an issue holds a
  shortcut. Doc comments on `pub` items in `src/` and `// SAFETY:` notes stay. `cargo test` fails on a comment not in
  `tests/comments.ratchet`; after deleting one, run `COMMENT_RATCHET=prune cargo test --locked --test comments`.
- Update the README, crate docs and `CHANGELOG.md` (`[Unreleased]`) with any user-visible change. The version and
  the release headings are set by release-plz (`docs/releasing.md`).
- Public enums and events are `#[non_exhaustive]`; error codes are API and stay stable.
- Commit messages use Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`).
- So do PR titles, which become the squash commit on `main`: CI checks them with `cog verify` (`cog.toml`), and
  `lefthook.yml`'s pre-commit hook runs `cargo fmt --check` and the comment ratchet (`lefthook install` once).
