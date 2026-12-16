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

- **Live camera preview** in your layout (Camera2 on Android, AVFoundation on iOS), filling the view like a photo app's
  viewfinder.
- **13 formats**: QR, Aztec, Data Matrix, PDF417, Code 128/39/93, Codabar, EAN-13/8, ITF, UPC-A/E. Only QR is built
  in by default; the others are [Cargo features](#formats), so an app carries only the decoders it reads.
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
| Android (API 26+) | Back or front camera (Camera2) | `true` on devices with a camera |
| iOS (15+) | Back or front wide-angle camera (AVFoundation) | `true` on iPhones and iPads; `false` in the simulator and on Mac Catalyst |
| Desktop, web | Shows only its children; `onError` with `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` while active | `false` |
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
    "nsh-scanner": "^0.1.0"
  }
}
```

### Formats

Only QR codes are built in by default. Turn on the other formats with the crate's features, in `nsh.json` (or in
`Cargo.toml` for a Rust app):

```json
{
  "dependencies": {
    "nsh-scanner": { "version": "^0.1.0", "features": ["linear"] }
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
| Android | The `CAMERA` permission in the manifest, the camera features as not required, and the preview's Java classes | Nothing |
| iOS | `NSCameraUsageDescription` in `Info.plist`, worded "The app scans codes with the camera." | Word it yourself in `nsh.json` (below); yours wins |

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
| `onPaused` | `{ codes }` | The view now holds a frame. `codes` are all the codes in it (maybe none). Once per pause. |
| `onPausedLayout` | `{ codes }` | While paused, the view rotated or resized: the same codes at their new places. Not sent if `onPaused` had none. |
| `onError` | `{ code, message }` | The camera did not start, or stopped. Branch on `code`; `message` is for people and may change. |

A camera start is `active` turning true, the app returning from the background, or a restart after an error. A
camera that starts while paused sends `onReady` when the pause ends.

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
  rawValue: string;
  format: BarcodeFormat;
  boundingBox: Rect; // { x, y, width, height }, in the ScannerView's points
  points: Point[]; // 2D code: four corners, clockwise from the one nearest the top-left. Linear code: two ends.
}
```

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
  the back camera.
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

### Pausing

`paused` holds a frame on screen and stops reading. The held frame is the newest one codes were read in, if that was
in the last half second, and otherwise the newest frame. It is shown as the scanner read it, a little softer than the
live preview. The camera stays open, so scanning resumes at once, and every code in view counts as new again.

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
- A code with the same format and text in view twice is reported once.
- A code counts as new again after one second out of view.
- A linear code is reported once two frames in a row read it, a 2D code at once: stripes that are no code (wood
  grain, fabric) now and then read as a short linear one for a frame.
- Frames are analyzed at up to 1280 pixels on their longer side.

## Recipes

### A scan frame with corner brackets

```tsx
<ScanArea class="pointer-events-none aspect-square w-[72%]" maskClass="bg-black/50">
  <View class="absolute left-0 top-0 size-8 rounded-tl-lg border-l-4 border-t-4 border-white" />
  <View class="absolute right-0 top-0 size-8 rounded-tr-lg border-r-4 border-t-4 border-white" />
  <View class="absolute bottom-0 left-0 size-8 rounded-bl-lg border-b-4 border-l-4 border-white" />
  <View class="absolute bottom-0 right-0 size-8 rounded-br-lg border-b-4 border-r-4 border-white" />
  <View class="absolute inset-x-0 top-full items-center pt-4">
    <Text class="text-white">Point at a QR code</Text>
  </View>
</ScanArea>
```

In a real app, use your theme's tokens instead of `black` and `white`.

### Show a result, then scan again

A code that stays in view is not reported again, so a dialog that just closes would never see the same code twice.
Pause instead: the frame holds while the dialog shows, and every code in view is new once you go on.

```tsx
const held = signal(false);

<ScannerView
  paused={held()}
  onScan={() => held.set(true)}
  onPaused={({ codes }) => showResults(codes, () => held.set(false))}
/>;
```

- Draw over the held frame from `onPaused`'s codes: `onScan`'s may be a frame or two older and have moved.
- If `onPaused` has no codes, there is nothing to draw over: show `onScan`'s codes without highlights.
- If the user rotates the phone while paused, `onPausedLayout` gives the same codes at their new places. Move your
  highlights there; don't open anything again.
- Pausing on the first `onScan` holds the moment the first code appeared. If the user may be framing several codes,
  pause a moment later (the demo waits 300 ms), and `onPaused` will report all of them.

### Accept only your own codes

Pairing with a device, joining a room: only codes your app made mean anything. Act on those and let the others pass;
the camera keeps reading, and each code is reported once while it stays in view, so a wrong one shows its hint once.

```tsx
const PREFIX = "myapp-pair:";
const hint = signal("Point at the pairing code");

<ScannerView
  class="flex-1"
  onScan={({ codes }) => {
    const pairing = codes.find((code) => code.rawValue.startsWith(PREFIX));
    if (pairing) pair(pairing.rawValue.slice(PREFIX.length));
    else hint.set("That's not a pairing code");
  }}
>
  <Text class="absolute bottom-8 self-center text-white">{hint()}</Text>
</ScannerView>;
```

- Narrow `formats` first: a format you don't read costs nothing.
- While `pair` runs, set `paused` (or `active={false}`) so a second read can't start it again.

### Zoom stops the camera has

`onReady` tells each camera's `maxZoom` at every start, and the front camera's is often 1. Offer the stops it reaches,
and bring the zoom back within them when the camera changes.

```tsx
const zoom = signal(1);
const stops = signal([1]);

<ScannerView
  class="flex-1"
  zoom={zoom()}
  onReady={({ maxZoom }) => {
    const reach = [1, 2, 4].filter((stop) => stop <= maxZoom);
    stops.set(reach);
    zoom.set(Math.min(zoom(), reach[reach.length - 1]));
  }}
>
  <If when={stops().length > 1}>
    <View class="absolute bottom-8 flex-row gap-2 self-center">
      <Each of={stops()}>
        {(stop) => (
          <Button onPress={() => zoom.set(stop())}>
            <Text class="text-white">{`${stop()}×`}</Text>
          </Button>
        )}
      </Each>
    </View>
  </If>
</ScannerView>;
```

The torch works the same way: a button only while `onReady`'s `torch` is true ([Camera controls](#camera-controls)).

### Tell the user what went wrong

Each error code needs its own answer. Only `EACCES` is the user's to fix, in the system settings; send nobody there
for the others.

```tsx
import { effect, lifecycle, signal, untracked } from "nsh";
import { AppSettings } from "nsh/mobile";
import { ScannerView, Scanner } from "nsh-scanner";

const messages: Record<string, string> = {
  EACCES: "Allow the camera for this app in Settings to scan.",
  EBUSY: "Another app is using the camera. Close it, then try again.",
  ERR_FEATURE_UNAVAILABLE_ON_PLATFORM: "This device has no camera to scan with.",
  ERR_PERMISSION_UNDECLARED: "This build of the app can't use the camera.",
};
// Only the settings or a new build fix these: no Try Again.
const final = ["EACCES", "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM", "ERR_PERMISSION_UNDECLARED"];

const problem = signal<string | null>(null);

// Back from Settings with the camera allowed: start again.
effect(() => {
  if (lifecycle() === "active" && untracked(problem) === "EACCES" && Scanner.access() === "granted") {
    problem.set(null);
  }
});

<ScannerView class="flex-1" active={problem() === null} onError={({ code }) => problem.set(code)}>
  <If when={problem()}>
    {(code) => (
      <View class="absolute inset-x-4 bottom-8 gap-3">
        <Text class="text-white">{messages[code()] ?? "The camera stopped. Try again."}</Text>
        <If when={code() === "EACCES"}>
          <Button onPress={() => void AppSettings.open()}>
            <Text class="text-white">Open Settings</Text>
          </Button>
        </If>
        <If when={!final.includes(code())}>
          <Button onPress={() => problem.set(null)}>
            <Text class="text-white">Try Again</Text>
          </Button>
        </If>
      </View>
    )}
  </If>
</ScannerView>;
```

- `active={problem() === null}` makes Try Again restart the camera: it starts when `active` turns true again.
- `EIO`, and codes later releases add, get the default message and Try Again.
- To ask before the camera ever starts, check `Scanner.access()` first, as
  [`examples/scan-demo`](https://github.com/DOHEX/nsh-scanner/tree/main/examples/scan-demo) does.

### Read a code in a picture

`Decoder` reads any image you can turn gray, such as a photo the user picked. Here the
[`image`](https://crates.io/crates/image) crate opens it; `Effort::Thorough` also reads codes on end and light codes
on dark, which a single image is worth.

```rust
use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, DetectedBarcode, Effort, LumaImage};

fn codes_in(path: &std::path::Path) -> image::ImageResult<Vec<DetectedBarcode>> {
    let gray = image::open(path)?.to_luma8();
    let image = LumaImage::new(gray.as_raw(), gray.width(), gray.height())
        .expect("a gray image has width × height bytes");
    let options = DecoderOptions::default()
        .with_formats([BarcodeFormat::QrCode])
        .with_effort(Effort::Thorough);
    Ok(Decoder::new(options).decode(&image))
}
```

The codes' `points` are in the picture's pixels. To read pictures from TSX, export a function like this one from
your app's own nshm ([Building with Rust](https://nsh.dev/docs/rust.md)).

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
| `show` | `[codes]` | What the camera sees from now on (`[]` for nothing). Running, unpaused views send `onScan` for codes they hadn't seen, if in their `formats`. A code is `{ rawValue }`, optionally with `format` (default `"qr_code"`), `boundingBox` and `points` in view points; without a place it sits in the middle of the part read. |
| `layout` | `[codes]` | Paused views rotated: `onPausedLayout` with these codes, as given. Fails if no paused view holds codes. |
| `fail` | `[code, message?]` | Running cameras stop with `onError`. They restart when `active` turns true again or the app returns from the background. Fails if no camera runs. |
| `access` | `[access]` | What `Scanner.access()` returns from now on (`"granted"` at first). A view starting while `"denied"` reports `EACCES`; while `"unavailable"`, `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`, and `available()` is false; while `"undeclared"`, `ERR_PERMISSION_UNDECLARED`. |
| `answer` | `[access]` | What the user answers when asked (`"granted"` at first), by `requestAccess()` or by a view starting while `"notDetermined"`. |
| `device` | `[{ torch?, maxZoom?, front? }]` | What the camera can do from its next start: whether the back camera has a torch (`true` at first), how far it zooms (`4`), whether there is a front camera (`true`). `onReady` tells the view's. |
| `views` | `[]` | Each `ScannerView`, in creation order: `{ running, paused, formats, torch, zoom, facing, tapToFocus }`. `torch` is whether the light is on: asked for, running, on the back camera, which has one. `zoom` is as the camera uses it, within its `maxZoom`. |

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
| 0.1 | 0.9 | 1.97 (`nsh-core`'s) |

Changes are in the [changelog](https://github.com/DOHEX/nsh-scanner/blob/main/CHANGELOG.md).

## Developing

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --all-features
android/build.sh --check     # the committed AAR matches android/java and android/AndroidManifest.xml
cargo clippy --target aarch64-apple-ios -- -D warnings   # on a Mac with Xcode
```

In `examples/scan-demo`: `nsh check`, `nsh build`, `nsh test`.

To try the iOS camera on a device without a Mac, run the "iOS demo package" workflow from the Actions tab: its
artifact is the demo as an unsigned `.ipa`, which a sideloading tool (Sideloadly, AltStore) signs with your Apple ID and
installs.

NSH packages Java as jars and Android libraries (AARs), never as sources, so `android/nsh-scanner.aar` is committed:
the classes of `android/java` and `android/AndroidManifest.xml`. After changing either, run `android/build.sh` and
commit the AAR together with them. It needs the JDK major version
in `android/.java-version` and the Android SDK's API 35 platform and build tools. It also checks that the Java
native methods match the ones `src/android.rs` registers.

Design decisions are recorded in [`docs/adr`](https://github.com/DOHEX/nsh-scanner/tree/main/docs/adr).

## License

[Apache-2.0](https://github.com/DOHEX/nsh-scanner/blob/main/LICENSE)
