# nsh-scanner

[![crates.io](https://img.shields.io/crates/v/nsh-scanner.svg)](https://crates.io/crates/nsh-scanner)
[![docs.rs](https://img.shields.io/docsrs/nsh-scanner)](https://docs.rs/nsh-scanner)
[![CI](https://github.com/DOHEX/nsh-scanner/actions/workflows/ci.yml/badge.svg)](https://github.com/DOHEX/nsh-scanner/actions/workflows/ci.yml)
[![License](https://img.shields.io/crates/l/nsh-scanner.svg)](https://github.com/DOHEX/nsh-scanner/blob/main/LICENSE)

Live QR code and barcode scanning for [Native Shell (NSH)](https://nsh.dev) apps.

`nsh-scanner` is an [nshm](https://nsh.dev/docs/nshm.md): put a `ScannerView` in your layout, get the camera's live
preview, and receive the codes it sees, already placed in the view's own points. Decoding happens in Rust
([rxing](https://crates.io/crates/rxing)), so every platform runs the same decoder.

The library draws nothing over the camera. Scan frames, masks, highlights, hints and result sheets are your own
views, so the scanner fits your app's design instead of the other way round.

<!-- TODO: add a screenshot or GIF of examples/scan-demo here. -->

## Features

- **Live camera preview** in your layout (via [`nsh-camera-kit`](https://github.com/DOHEX/nsh-camera-kit): Camera2 on Android, AVFoundation on iOS and macOS, V4L2 on Linux, Media Foundation on Windows), filling the view like a photo app's
  viewfinder.
- **13 formats**: QR, Aztec, Data Matrix, PDF417, Code 128/39/93, Codabar, EAN-13/8, ITF, UPC-A/E. Only QR is built
  in by default; the others are [Cargo features](#formats), so an app carries only the decoders it reads.
- **What a code holds, all of it**: its text, and its bytes as they were encoded (binary content, any character set),
  whether it holds GS1 data (GS1-128, GS1 QR and Data Matrix, fields apart), and its place among the QR codes that
  hold one content (Structured Append).
- **Codes in view coordinates**: each code's bounding box and corner points are in the `ScannerView`'s points, ready
  to draw highlights over.
- **Scan area**: a `ScanArea` limits reading to part of the view (faster) and can draw a mask outside it.
- **Pause and hold a frame** while you show a result; every code in view is reported again when you go on.
- **Camera controls**: torch, zoom, the front camera, and tap to focus.
- **Each code reported once** while it stays in view, so you get no flood of duplicate events.
- **Camera permission helpers**: `Scanner.available()`, `access()` and `requestAccess()`.
- **Headless testing**: under `nsh test` a fake camera lets tests show the scanner codes.
- **Rust decoder** you can use on its own, on any grayscale image.

## Platforms

| Platform | What `ScannerView` does | `Scanner.available()` |
|---|---|---|
| Android (API 26+) | Back or front camera (Camera2 via `nsh-camera-kit`) | `true` on devices with a camera |
| iOS (15+) | Back or front camera (AVFoundation via `nsh-camera-kit`) | `true` on iPhones and iPads; `false` in the simulator and on Mac Catalyst |
| macOS / Linux / Windows | Built-in or external camera (via `nsh-camera-kit`) | `true` when a camera is attached |
| Web | Shows only its children; `onError` with `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` while active | `false` |
| `nsh test` (headless) | A fake camera that tests control ([Testing](#testing)) | `true` |

## Quick start

### Install

```sh
nsh add nsh-scanner
```

which adds it to your app's `nsh.json`:

```json
{
  "dependencies": {
    "nsh-scanner": "^0.3.0"
  }
}
```

### Formats

Only QR codes are built in by default. Turn on the other formats with the crate's features, in `nsh.json` (or in
`Cargo.toml` for a Rust app):

```json
{
  "dependencies": {
    "nsh-scanner": { "version": "^0.3.0", "features": ["linear"] }
  }
}
```

| Feature | Formats | Adds about |
|---|---|---|
| `qr` (default) | `qr_code` | 440 KB |
| `linear` | `ean_13`, `ean_8`, `upc_a`, `upc_e`, `code_128`, `code_39`, `code_93`, `codabar`, `itf` | 140 KB |
| `2d` | `aztec`, `data_matrix`, `pdf417` | 410 KB |

The sizes are what each adds to a stripped, LTO-built library on x86_64; arm64's are close. A format whose feature is
off is still a valid name in `formats`, but reads nothing, and the decoder logs a warning naming the feature.
`BarcodeFormat::is_enabled()` tells a Rust caller whether this build reads a format.

Your development machine and CI need a Rust toolchain, since the app's hosts are built with Cargo
([Building with Rust](https://nsh.dev/docs/rust.md)).

### Permissions

Your app declares nothing for the camera: `nsh` reads the crate's metadata when it builds the app.

| Platform | What the crate adds | What your app may do |
|---|---|---|
| Android | The `CAMERA` permission and non-required camera features via `nsh-camera-kit`'s manifest-only AAR (no Java classes) | Nothing |
| iOS / macOS | `NSCameraUsageDescription` (and macOS camera entitlement) via `nsh-camera-kit` | Word `NSCameraUsageDescription` yourself in `nsh.json` (below); yours wins |

```json
{
  "ios": {
    "infoPlist": {
      "NSCameraUsageDescription": "Scan the QR code on your ticket."
    }
  }
}
```

`ScannerView` asks the user for the camera when it starts. To explain first why the app scans, show your own screen
and call `Scanner.requestAccess()` from it. If the user refused, `onError` has `EACCES` and only the system settings
can change that. An app built without the permission (not by `nsh`) gets `ERR_PERMISSION_UNDECLARED` and
`access()` answers `"undeclared"`, instead of the system ending the app.

On Android the crate declares `android.hardware.camera.any`, `android.hardware.camera` and
`android.hardware.camera.autofocus` with `android:required="false"`. Without them, app stores such as Google Play read
the `CAMERA` permission as needing a back camera with autofocus and hide the app from devices without one (some
tablets, Chromebooks, TVs). The app still installs there, and `Scanner.available()` tells whether it can scan. An app
that is nothing without a camera can make the stores require one: the features of every library the app carries are
joined, and one declaring a feature required wins, so list an Android library (`.aar`) in `nsh.json`'s
`android.libraries` whose manifest has

```xml
<uses-feature android:name="android.hardware.camera.any" android:required="true" />
```

### Scan

```tsx
import { ScanArea, ScannerView } from "nsh-scanner";

<ScannerView
  class="flex-1 items-center justify-center"
  formats={["qr_code", "ean_13"]} // ean_13 needs the `linear` feature
  onScan={({ codes }) => open(codes[0].rawValue)}
  onError={({ code }) => code === "EACCES" && showPermissionHelp()}
>
  <ScanArea class="aspect-square w-[72%]" maskClass="bg-black/50" />
</ScannerView>
```

[`examples/scan-demo`](https://github.com/DOHEX/nsh-scanner/tree/main/examples/scan-demo) is a complete app: permission screen, scan frame, highlights, choosing
one of several codes, and a result sheet.

## API

### `ScannerView`

The camera's live view, with your views (its children) drawn over it. The preview fills the element and is cropped
on the sides where the element is narrower.

| Prop | Default | |
|---|---|---|
| `active` | `true` | Whether the camera runs. It also stops while the app is in the background and restarts when it comes back. |
| `paused` | `false` | Hold a frame and stop reading. See [Pausing](#pausing). |
| `formats` | `["qr_code"]` | The formats to read. Each extra format costs time on every frame. Formats other than QR need their [feature](#formats). |
| `code39Extended` | `false` | Read `code_39` as [Full ASCII](#code-39-full-ascii). Only applies when `formats` includes `"code_39"`. |
| `torch` | `false` | Light the camera's torch while it runs. Does nothing on a camera without one; `onReady` tells. |
| `zoom` | `1` | How far to zoom in: `2` shows the middle half. Kept between 1 and the `maxZoom` that `onReady` tells. |
| `facing` | `"back"` | Which camera: `"back"` or `"front"`. Changing it restarts the camera. See [Camera controls](#camera-controls). |
| `tapToFocus` | `true` | A tap on the camera focuses there for a few seconds. Taps on your views over it stay theirs. |
| `accessibilityLabel` | | What screen readers say for the camera. |
| `children` | | Your views over the camera. A `ScanArea` among them sets the part that is read. |

| Event | Data | When |
|---|---|---|
| `onReady` | `{ torch, maxZoom }` | The preview shows its first frame, once per camera start. The view shows no picture before this, so bring in your overlay here. `torch` is whether this camera has a torch, `maxZoom` how far it zooms (1: not at all). |
| `onScan` | `{ codes }` | New codes came into view. |
| `onPaused` | `{ codes }` | Once per pause, the codes read in the held frame (possibly none). [Pausing](#pausing) explains how linear codes are confirmed. |
| `onPausedLayout` | `{ codes }` | While paused, the view rotated or resized: the same codes at their new places. Not sent if `onPaused` had none. |
| `onError` | `{ code, message }` | The camera did not start, or stopped. Branch on `code`; `message` is for people and may change. |

Turning on `active`, returning from the background, switching cameras and restarting after an error each
start a new scan. Each successful start sends one `onReady` and treats every code as new, even on a quick
return. A camera that starts while paused sends `onReady` when the pause ends. A failed start sends one
`onError`.

**Error codes**

| `code` | Meaning |
|---|---|
| `EACCES` | The user refused the camera. Only the system settings can change that. |
| `EBUSY` | Another app is using the camera. |
| `EIO` | The camera failed. |
| `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` | There is no camera to scan with on this platform, or none facing the way `facing` asks. |
| `ERR_PERMISSION_UNDECLARED` | The app does not declare the camera's permission: a mistake in how it was built, not the user's answer, so don't send the user to the settings. An app built by `nsh` declares it. |

Rust has them as constants: `nsh_scanner::DENIED`, `BUSY`, `FAILED`, `UNAVAILABLE` and `UNDECLARED`. Later releases may add codes,
so give your branch a default. After an error the camera tries again when `active`
turns true again, `facing` changes, or the app comes back from the background.

**Formats** use the names of the web's `BarcodeDetector`: `qr_code`, `aztec`, `data_matrix`, `pdf417`, `code_128`,
`code_39`, `code_93`, `codabar`, `ean_13`, `ean_8`, `itf`, `upc_a`, `upc_e`.

**Each code** is a `DetectedBarcode`:

```ts
interface DetectedBarcode {
  rawValue: string; // the text
  bytes: Uint8Array; // the bytes, as they were encoded
  format: BarcodeFormat;
  gs1: boolean; // whether it holds GS1 data
  sequence?: Sequence | null; // its place among the QR codes of one content
  boundingBox: Rect; // { x, y, width, height }, in the ScannerView's points
  points: Point[]; // 2D code: four corners, clockwise from the one nearest the top-left. Linear code: two ends.
}

interface Sequence {
  index: number; // 0 for the first
  total: number; // how many codes hold the content: 2 to 16
  parity: number; // the content's parity, the same in each of its codes
}
```

`rawValue` is what most apps read: a link, a product number. `bytes` are for content that is no text, such as a key or
compressed data, and for text in a character set the app decodes itself. Without a declared character set (ECI), a
code's `rawValue` has a character for each byte, except a QR code's UTF-8 or Shift_JIS text, which reads as that text;
`bytes` are what it holds either way. Codes are told apart by their format and `bytes`.

A code with `gs1` holds GS1 application identifiers, each followed by its data, as GS1-128, GS1 QR codes and GS1 Data
Matrix carry them. `(01)09501101530003 (10)AB12 (17)250101` reads as `"010950110153000310AB12\u001d17250101"`: a GS
character (`\u001d`) ends a field of varying length that another follows. Read the fields with a GS1 library. EAN,
UPC and ITF codes carry a GTIN but no identifiers: their `gs1` is false.

A QR code with a `sequence` holds part of a content too large for one code (Structured Append). Join the `bytes` of the
codes of one `total` and `parity`, in the order of their `index`.

A 2D code's `points` are its four corners however it is turned, in perspective too, so joining them in order draws
its outline. A linear code's `points` are the two ends of the line read across it, so its `boundingBox` has no
height: give its highlight a minimum size.

### Camera controls

`torch`, `zoom` and `facing` are yours to show buttons for, since only you know where they fit. Show them when
`onReady` says the camera has them: a torch button when `torch` is true, a zoom control up to `maxZoom`.

```tsx
const light = signal(false);
const canLight = signal(false);
const front = signal(false);

<ScannerView
  class="flex-1"
  torch={light()}
  facing={front() ? "front" : "back"}
  onReady={({ torch }) => canLight.set(torch)}
  onScan={({ codes }) => show(codes[0])}
>
  <If when={canLight()}>
    <Button class="absolute bottom-8 left-8" onPress={() => light.set(!light())}>
      <Text class="text-white">{light() ? "Light off" : "Light on"}</Text>
    </Button>
  </If>
  <Button class="absolute bottom-8 right-8" onPress={() => front.set(!front())}>
    <Text class="text-white">Switch camera</Text>
  </Button>
</ScannerView>;
```

- **Torch**: it lights only while the camera runs, and only on a camera that has one. Most front cameras have none,
  so `onReady` tells `torch: false` for them.
- **Zoom** is applied to the live preview and to what is read, so small or distant codes read better zoomed in.
- **The front camera** shows a mirror image, as a selfie camera does. Codes are still read the right way round, and
  their `boundingBox` and `points` are where the mirror image shows them, so highlights line up. A device without a
  front camera sends `onError` with `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`; setting `facing` back to `"back"` starts
  the back camera. On a device with only a front camera, use `facing="front"`. The demo tries the front
  camera once if the back camera is unavailable at startup.
- **Tap to focus** holds the focus (and exposure, where the camera can) on the tapped spot for 4 seconds, then the
  camera focuses on its own again. Taps do nothing while paused, or on a camera that cannot focus on a spot.

### `ScanArea`

The part of its `ScannerView` that is read, wherever its classes place it among the view's children (or deeper).
Fewer pixels read faster. It draws nothing itself. Use at most one per view.

| Prop | |
|---|---|
| `maskClass` | Classes for a mask over the camera outside the area, such as `"bg-black/50"`. No mask without it. |
| `maskStyle` | A style for the mask on top of `maskClass`, such as a `createMotion` style to fade it in. |
| `children` | What you draw in the area: corner brackets, a scan line. |

The area is measured whenever it or the scanner's view is laid out. Its transforms do not move what is read.

### `Scanner`

| Function | |
|---|---|
| `available(): Promise<boolean>` | Whether there is a camera that `ScannerView` can scan with. |
| `access(): CameraAccess` | `"granted"`, `"notDetermined"`, `"denied"`, `"unavailable"` or `"undeclared"` (the app does not declare the camera's permission). Asks nothing. |
| `requestAccess(): Promise<CameraAccess>` | Shows the system prompt when it still can. `ScannerView` asks by itself when it starts; ask earlier if you want to explain first why the app scans. |

### Code 39 Full ASCII

Enable the [`linear` feature](#formats) and include `"code_39"` in `formats`. Standard Code 39 preserves
literal characters by default. If your labels use Full ASCII, enable the conversion explicitly.

```tsx
<ScannerView formats={["code_39", "qr_code"]} code39Extended={true} />
```

The same bars can mean `12+A+B` in standard Code 39 or `12ab` in Full ASCII. Both report `format: "code_39"`.
With `code39Extended` enabled, `rawValue` contains the decoded text and `bytes` its ASCII bytes, including any
control characters. If a pair is invalid or incomplete, as in `$10` or `50%`, the scanner skips that code
without emitting `onError`. Other formats in the frame are unaffected.

In Rust, use `DecoderOptions::default().with_formats([BarcodeFormat::Code39]).with_code39_extended(true)`.

### Pausing

`paused` freezes the live preview via `nsh-camera-kit` and stops reading new frames. The scanner reads the newest
cropped frame thoroughly, preferring the last frame it found codes in on the same camera within half a second.
Switching cameras clears that history for future pauses. The camera stays open, so scanning resumes at once and
every code in view counts as new again. If `paused` changes while the camera is busy or interrupted, the most recent
value applies when the camera can act on it.

`onPaused` includes a linear code only when two different scan lines in that frame agree on its format and bytes.
If the first two disagree, the scanner tries a third. This reduces false positives, but a damaged code readable
on only one line may be missing. A single read still suffices for a 2D code.

`paused` controls what the view shows; `active` controls whether the camera runs. Set them independently, in either
order:

- Pausing while the camera is stopped holds the camera's last frame. Only before the camera's first frame is there
  nothing to hold, and then `onPaused` has no codes.
- While paused, the camera still stops and starts with `active` and the app's background state, behind the held
  frame.
- So you can close the camera while a result is shown over the held frame: `paused={true} active={false}`.
- Resuming while the camera is stopped removes the held frame.

## Limits

These are the current limits, not promises; later releases may read more.

- Each frame reads at most one linear code (EAN, UPC, Code 128 and the like) and four 2D codes (QR, Aztec,
  Data Matrix, PDF417).
- A code with the same format and bytes in view twice is reported once. This also applies to `onPaused`
  and `onPausedLayout`, which keep the first detection's position.
- A code counts as new again after one second out of view.
- `onScan` reports a linear code once two frames in a row read it, a 2D code at once. Stripes such as wood grain
  or fabric can look like a short linear code in one frame.
- Frames are analyzed at up to 1280 pixels on their longer side.
- `bytes` come from what rxing tells. They are exact for QR codes, and for the other formats without a declared
  character set. An Aztec or PDF417 code that declares one (rxing does not tell that it does) has, for UTF-8 text of
  ISO-8859-1's characters only (`café`), a byte for each character rather than its UTF-8, and for another set
  (Shift_JIS) its text's UTF-8.
- An Aztec code's `gs1` is false: rxing does not tell whether it holds GS1 data.

## Recipes

The [recipes](https://github.com/DOHEX/nsh-scanner/blob/main/docs/recipes.md) show common
screens in TSX, each in a few lines:

- [A scan frame with corner brackets](https://github.com/DOHEX/nsh-scanner/blob/main/docs/recipes.md#a-scan-frame-with-corner-brackets): a `ScanArea` with a mask and a hint.
- [Show a result, then scan again](https://github.com/DOHEX/nsh-scanner/blob/main/docs/recipes.md#show-a-result-then-scan-again): pause while a result shows, so the same code reads again
  afterwards.
- [Accept only your own codes](https://github.com/DOHEX/nsh-scanner/blob/main/docs/recipes.md#accept-only-your-own-codes): act on codes with your prefix, let the others pass.
- [Zoom stops the camera has](https://github.com/DOHEX/nsh-scanner/blob/main/docs/recipes.md#zoom-stops-the-camera-has): offer only the zooms `onReady`'s `maxZoom` allows.
- [Tell the user what went wrong](https://github.com/DOHEX/nsh-scanner/blob/main/docs/recipes.md#tell-the-user-what-went-wrong): a message per error code, and the system settings only
  for `EACCES`.

To read a code in a picture, such as a photo the user picked, see
[`Decoder`](https://docs.rs/nsh-scanner/latest/nsh_scanner/struct.Decoder.html)'s documentation.

## Testing

Under `nsh test` the app runs headless and `ScannerView` uses a fake camera. It starts as if the user allowed the
camera and it sees nothing. Tests control it with `app.fake("nsh-scanner/camera", method, args)`:

```tsx
const app = await open("./App.tsx");
await app.waitFor("Point at a QR code");
await app.fake("nsh-scanner/camera", "show", [[{ rawValue: "https://nsh.dev" }]]);
await app.waitFor("https://nsh.dev");
```

| Method | Args | |
|---|---|---|
| `show` | `[codes]` | What the camera sees from now on (`[]` for nothing). Running, unpaused views send `onScan` for codes they hadn't seen, if in their `formats`. A code is `{ rawValue }`, optionally with `format` (default `"qr_code"`), `bytes` (a `Uint8Array` or an array of numbers; default the UTF-8 of `rawValue`), `gs1` (default `false`), `sequence`, and `boundingBox` and `points` in view points; without a place it sits in the middle of the part read. |
| `layout` | `[codes]` | Paused views rotated. Sends `onPausedLayout` with the first detection of each format and byte sequence. Fails if no paused view holds codes. |
| `fail` | `[code, message?]` | Running cameras stop with `onError`. They restart when `active` turns true again or the app returns from the background. Fails if no camera runs. |
| `access` | `[access]` | What `Scanner.access()` returns from now on (`"granted"` at first). A view starting while `"denied"` reports `EACCES`; while `"unavailable"`, `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`, and `available()` is false; while `"undeclared"`, `ERR_PERMISSION_UNDECLARED`. |
| `answer` | `[access]` | What the user answers when asked (`"granted"` at first), by `requestAccess()` or by a view starting while `"notDetermined"`. |
| `device` | `[{ torch?, maxZoom?, back?, front? }]` | From the next start, whether the back camera has a torch (`true` at first), how far it zooms (`4`), and whether the device has a back camera and a front camera (both `true`). |
| `views` | `[]` | Each `ScannerView`, in creation order: `{ running, paused, formats, torch, zoom, facing, tapToFocus }`. `torch` is whether the light is on: asked for, running, on the back camera, which has one. `zoom` is as the camera uses it, within its `maxZoom`. |

The fake's `show` and `layout` take already decoded values. For a Full ASCII label that reads `12ab`, supply
`{ format: "code_39", rawValue: "12ab" }`. The `views` result includes `code39Extended: true` only when enabled.

The fake behaves like a device: a pause holds what the camera saw last and reports its codes, every code in view is
new after a pause or a start, and each start sends `onReady`. It keeps no time, so a code leaves view only when a
`show` leaves it out. `Scanner`'s functions answer from the fake; to start the app with a different access, replace
them with `open`'s `modules`.

## Rust

The decoder works on any grayscale image, such as the luminance plane of a camera frame:

```rust
use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, LumaImage, Region, Rotation};

let frame = vec![128u8; 1280 * 720];
let image = LumaImage::new(&frame, 1280, 720)
    .expect("1280 × 720 bytes")
    .rotated(Rotation::Clockwise90);
let options = DecoderOptions::default()
    .with_formats([BarcodeFormat::QrCode, BarcodeFormat::Ean13])
    .with_region(Region::new(0.1, 0.3, 0.8, 0.4));
let codes = Decoder::new(options).decode(&image);
```

The reader is a port of Java's ZXing. If it panics on an image, `decode` finds no codes in that image, logs the panic
and reads the next image with new readers. `try_decode` does the same without logging and returns
`Err(DecodeError::ReaderPanicked)`, so you can tell such an image from one without codes. A build with
`panic = "abort"` aborts instead.

`ScannerViewEvent`, its variants and the error codes may grow in later releases: match with a default arm and `..`.

The API documentation is on [docs.rs](https://docs.rs/nsh-scanner), built with every format feature on. The API is the
same on every platform and with any features, so it covers Android and iOS too.

## Versions

`nsh-scanner` exposes `nsh-core`'s types, so each minor version follows one NSH minor version:

| nsh-scanner | NSH (`nsh-core`) | Rust |
|---|---|---|
| 0.3 | 0.11 | 1.97 (`nsh-core`'s) |
| 0.2 | 0.10 | 1.97 (`nsh-core`'s) |
| 0.1 | 0.9 | 1.97 (`nsh-core`'s) |

Changes are in the [changelog](https://github.com/DOHEX/nsh-scanner/blob/main/CHANGELOG.md).

## Developing

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --all-features
cargo clippy --target aarch64-apple-ios -- -D warnings   # on a Mac with Xcode
```

In `examples/scan-demo`: `nsh check`, `nsh build`, `nsh test`, with the `nsh` CLI that `mise.toml` pins (`mise install`).

PR titles follow [Conventional Commits](https://www.conventionalcommits.org), since each becomes the squash commit on
`main`: CI checks them with cocogitto (`cog verify`), and `lefthook install` adds a pre-commit hook that runs
`cargo fmt --check`.

To try the demo app without building locally, run the "Android Demo Package" (`.apk`), "iOS Demo Package" (unsigned
`.ipa` for Sideloadly / AltStore), or "Desktop Demo Package" (`macOS`, `Linux`, `Windows`) workflow from the Actions
tab.

Camera capture, permissions, preview surfaces, and Android manifest metadata are provided by
[`nsh-camera-kit`](https://github.com/DOHEX/nsh-camera-kit).

Design decisions are recorded in [`docs/adr`](https://github.com/DOHEX/nsh-scanner/tree/main/docs/adr).

## License

[Apache-2.0](https://github.com/DOHEX/nsh-scanner/blob/main/LICENSE)
