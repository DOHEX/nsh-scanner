# 0023. Delegate camera capture, preview, and coordinate projection to `nsh-camera-kit`

Supersedes ADR 0001 (in-crate camera layers), ADR 0006 (YUV color frame copy and RGBA still overlay on pause), ADR 0007 (committed Java JAR/AAR), ADR 0011 (in-crate iOS AVFoundation backend), ADR 0020 (Android JNI class loader/threads), and ADR 0021 (iOS main-thread/session-queue plumbing).

## Context

`nsh-scanner` originally shipped its own Android Camera2 Java/JNI layer (`android/`, `src/android.rs`) and iOS AVFoundation Objective-C layer (`src/ios.rs`, `src/orientation.rs`) alongside `rxing` barcode decoding. Maintaining platform camera lifecycle, permissions, preview surfaces, orientation math, and YUV→RGBA still freezing inside `nsh-scanner` duplicated general-purpose camera infrastructure needed across NSH apps.

## Decision

1. **Depend on `nsh-camera-kit` for all camera hardware, permissions, preview, and geometry**:
   - `Scanner::available`, `Scanner::access`, and `Scanner::request_access` delegate to `nsh_camera_kit::Camera`.
   - `ScannerView` composes `nsh_camera_kit::CameraSession` and `nsh_camera_kit::camera_view()` (with `CameraViewFit::Cover` and `CameraViewMirror::Auto`), and links `nsh-camera-kit`'s native preview components transitively via `nsh.json` (`"exports": {}` + `"dependencies"`), requiring zero `nsh-platform-*` dependencies or `#[native_components(...)]` forwarding stubs in `nsh-scanner`.
   - Android manifest permissions/features and Apple `Info.plist`/entitlements are inherited transitively from `nsh-camera-kit`'s `[package.metadata.nsh]` metadata; `nsh-scanner` drops `android/`, `src/android.rs`, `src/ios.rs`, `src/orientation.rs`, `src/throttle.rs`, and `src/picture.rs`.
2. **Consume zero-copy luma planes and `ViewfinderGeometry`**:
   - `ScannerView` subscribes to `session.on_frame(...)` and reads `Frame::luma_plane()` directly without copying full-frame YUV or chroma planes (falling back to `Frame::crop_luma_into` only for non-unit pixel strides or non-YUV formats).
   - `<ScanArea>` projection into image space and detected barcode corner projection back into `ScannerView` points go through `nsh_camera_kit::ViewfinderGeometry`.
3. **Freeze the live preview natively on `paused`**:
   - Instead of copying full color frames on every frame and rendering an RGBA still overlay (`src/picture.rs`), `paused` calls `CameraSession::pause()` to freeze the native `CameraView` preview directly while `Pipeline` retains only the cropped upright luma window of the last scanned/received frame for thorough `onPaused` re-decoding and `onPausedLayout` re-projection.
4. **Preserve the `nsh-scanner` public API and headless fake**:
   - All TSX/Rust props, events, error codes (`EACCES`, `EBUSY`, `EIO`, `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`, `ERR_PERMISSION_UNDECLARED`), and the `"nsh-scanner/camera"` test fake remain unchanged. Headless integration tests (`tests/headless.rs`) now also exercise the full `CameraSession` → `on_frame` → `ViewfinderGeometry` → `rxing` pipeline via `nsh_camera_kit::FakeCamera`.

## Consequences

- `nsh-scanner` focuses solely on barcode/QR decoding, deduplication, `<ScanArea>` cropping, and its scanner UX API, with zero Java/JNI/Objective-C camera code.
- Desktop macOS, Linux, and Windows cameras work out of the box through `nsh-camera-kit` in addition to Android and iOS.
- Per-frame memory bandwidth drops significantly because only the cropped `<ScanArea>` luma bytes are copied to the decoder thread, with no chroma copying or YUV-to-RGBA conversion.
- On a fast pan at the instant of pausing, the frozen native preview shows the latest preview frame at full preview resolution while `onPaused` reports codes thoroughly re-decoded from the most recent analyzed frame.
