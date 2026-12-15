# nsh-scanner

[![CI](https://github.com/DOHEX/nsh-scanner/actions/workflows/ci.yml/badge.svg)](https://github.com/DOHEX/nsh-scanner/actions/workflows/ci.yml)

Live barcode and QR code scanning for [Native Shell (NSH)](https://nsh.dev) apps, as an
[nshm](https://nsh.dev/docs/nshm.md): the camera's preview in the layout, codes decoded in Rust
([rxing](https://crates.io/crates/rxing)), the same decoder on every platform.

The library draws nothing over the camera. The scan frame, its mask color, the highlights of codes, hints and
result sheets are the app's views, placed in the same points the codes are reported in.

## Platforms

| Platform | `ScannerView` | `Scanner.available()` |
|---|---|---|
| Android (API 26+) | The back camera (Camera2) | `true` on devices with a camera |
| iOS | Planned | `false` |
| Desktops, web | Children only; `onError` with `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` while active | `false` |
| Headless tests (`nsh test`) | A fake camera the test shows codes to ([Testing](#testing)) | `true` |

## Install

```sh
nsh add nsh-scanner
```

The crate declares the Android `CAMERA` permission and carries its Java classes, so the app lists nothing more.
Apps with a Rust nshm build their hosts with Cargo: the development machine and CI need a Rust toolchain
([Building with Rust](https://nsh.dev/docs/rust.md)).

## Use

```tsx
import { ScanArea, ScannerView } from "nsh-scanner";

<ScannerView
  class="flex-1 items-center justify-center"
  formats={["qr_code", "ean_13"]}
  onScan={({ codes }) => open(codes[0].rawValue)}
  onError={({ code }) => code === "EACCES" && showPermissionHelp()}
>
  <ScanArea class="aspect-square w-[72%]" maskClass="bg-black/50" />
</ScannerView>
```

### `ScannerView`

The camera's live view, filling the element as a photo app's viewfinder does (cut at the sides the element is
narrower in), with its children over it.

| Prop | Default | |
|---|---|---|
| `active` | `true` | Whether the camera runs. It also stops in the background and runs again when the app comes back. |
| `paused` | `false` | Holds a frame and reads nothing more: the newest frame codes were read in, if that was in the last half second, else the newest frame, shown as the scanner read it (a little softer than the live preview). The camera stays open, so it goes on at once; then every code in view is new. |
| `formats` | `["qr_code"]` | The formats read. Each one costs time on every frame. |
| `accessibilityLabel` | | What screen readers say of the camera. |
| `children` | | The app's views over the camera. A `ScanArea` among them is the part read. |

| Event | Data | |
|---|---|---|
| `onReady` | | The camera's preview shows its first frame: once for each start of the camera (`active` turning true, the app back from the background, after an error); a camera started while paused tells once the pause ends. Until the first, the view shows no picture: bring in what is drawn over the camera here. |
| `onScan` | `{ codes }` | Codes came into view. A code staying in view is reported once; out of view for a moment, after the camera started again or after a pause, it is new. |
| `onPaused` | `{ codes }` | The view holds a frame: every code in it, none perhaps, placed where the held frame shows them. Once for each pause, whether the camera stops or runs meanwhile. |
| `onPausedLayout` | `{ codes }` | The paused view turned with the display or changed size: `onPaused`'s codes, placed where the held frame shows them now. The pause goes on. Not told when `onPaused` had no codes. |
| `onError` | `{ code, message }` | The camera did not start, or stopped. Branch on `code`; `message` is for people and may change. |

`paused` is what the view shows, `active` whether the camera runs; set them apart, in either order. A pause while
the camera is stopped (not `active`, or the app in the background) holds the camera's last frame; only before its
first frame is there none, and `onPaused` tells no codes. While paused the camera stops and runs again as `active`
and the background say, under the frame held, which shows until the pause ends. So an app may close the camera
while a result shows over the held frame: `paused={true} active={false}`. Going on while the camera is stopped
takes the frame away.

Error codes: `EACCES` (the user refused the camera; only the system settings change that), `EBUSY` (another app has
the camera), `EIO` (the camera failed), `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` (no camera to scan with here). Later
releases may add codes: give a branch on them a default. The camera tries again when `active` turns true again or
the app comes back from the background.

Formats, named as the web's `BarcodeDetector` names them: `qr_code`, `aztec`, `data_matrix`, `pdf417`, `code_128`,
`code_39`, `code_93`, `codabar`, `ean_13`, `ean_8`, `itf`, `upc_a`, `upc_e`.

Each code is a `DetectedBarcode`:

```ts
interface DetectedBarcode {
  rawValue: string;
  format: BarcodeFormat;
  boundingBox: Rect; // { x, y, width, height }, in the ScannerView's points
  points: Point[]; // a 2D code's four corners, clockwise from the one nearest the top-left; a linear code's two ends
}
```

A 2D code's `points` are its four corners whichever way it is turned, in perspective too, so joining them in order
draws its outline. A linear code's are the two ends of the line read across it, and its `boundingBox` is as high as
that line, which is no height at all: give its highlight a minimum size.

### `ScanArea`

The part of its `ScannerView` that is read: wherever its classes lay it out among the view's children (or deeper).
Fewer pixels read faster. It draws nothing itself.

| Prop | |
|---|---|
| `maskClass` | Classes of the mask over the camera outside the area (`"bg-black/50"`). No mask without it. |
| `maskStyle` | The mask's style over `maskClass`, such as a `createMotion` style to fade it in. |
| `children` | What the app draws in the area: corner brackets, a scan line. |

One per view. It is measured whenever it or the scanner's view is laid out; its transforms do not move what is
read.

### `Scanner`

| Function | |
|---|---|
| `available(): Promise<boolean>` | Whether there is a camera `ScannerView` scans with. |
| `access(): CameraAccess` | `"granted"`, `"notDetermined"`, `"denied"` or `"unavailable"`. Asks nothing. |
| `requestAccess(): Promise<CameraAccess>` | Shows the system's prompt when it still can. `ScannerView` asks by itself when it starts; ask before to explain first why the app scans. |

## Limits

These are the current limits, not promises: later releases may read more.

- Each frame reads at most one linear code (EAN, UPC, Code 128 and the like) and four 2D codes (QR, Aztec,
  Data Matrix, PDF417).
- A code of the same format and text in view twice is reported once.
- A code is new again after a second out of view.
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

In a real app, use the theme's tokens instead of `black` and `white`.

### Show a result, then scan again

A code that stays in view is not reported again, so a dialog that only closes would never see it twice. Pause
instead: the frame holds while the dialog shows, and every code in view is new once it goes on.

```tsx
const held = signal(false);

<ScannerView
  paused={held()}
  onScan={() => held.set(true)}
  onPaused={({ codes }) => showResults(codes, () => held.set(false))}
/>;
```

Draw over the held frame from `onPaused`'s codes: `onScan`'s may be a frame or two earlier and have moved. When
`onPaused` has none, there is nothing to draw over: show `onScan`'s codes without highlights. When the user turns
the phone while paused, `onPausedLayout` tells the same codes where the turned frame shows them: move what is drawn
there, and open nothing again.

Pausing at the first `onScan` holds the moment the first code came into view. When the user may be framing several
codes, pause a moment later (the demo waits 300 ms): the view holds the newest frame codes were read in, and
`onPaused` tells all of its codes.

[`examples/scan-demo`](examples/scan-demo) is a complete app: permission screen, scan frame, highlights, a marker on
each of several codes to choose one, and a result sheet.

## Testing

`nsh test` runs the app headless, where `ScannerView` scans with a fake camera. It starts as on a device whose user
allowed the camera, seeing nothing, and the test shows it codes with `app.fake("nsh-scanner/camera", method, args)`:

| Method | Args | |
|---|---|---|
| `show` | `[codes]` | What the camera sees from now on (`[]`: nothing). A running view that is not paused tells `onScan` of the codes it did not see before: in its `formats`, centered in its `ScanArea`. A code is `{ rawValue }`, with a `format` (`"qr_code"` when left out), and a `boundingBox` and `points` in the view's points; without them it is at the middle of the part read. |
| `layout` | `[codes]` | The paused views turned: `onPausedLayout` with these codes, as given. Fails when no paused view holds codes. |
| `fail` | `[code, message?]` | The running cameras stop: `onError`. They run again when `active` turns true again or the app comes back from the background. Fails when no camera runs. |
| `access` | `[access]` | What `Scanner.access()` says from now on (`"granted"` at the start). A view starting while `"denied"` reports `EACCES`, while `"unavailable"` `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`, and `available()` is false then. |
| `answer` | `[access]` | What the user answers when asked (`"granted"` at the start): by `requestAccess()`, or by a view starting while `"notDetermined"`. |
| `views` | `[]` | Each `ScannerView`, in the order made: `{ running, paused, formats }`. |

A pause holds what the camera saw last and tells its codes; after a pause or a start every code in view is new, and
each start tells `onReady`, as on a device. The fake keeps no time: a code leaves view when a `show` leaves it out.
`Scanner`'s functions answer from the fake; to start the app with another access, stand in for them with `open`'s
`modules`.

```tsx
const app = await open("./App.tsx");
await app.waitFor("Point at a QR code");
await app.fake("nsh-scanner/camera", "show", [[{ rawValue: "https://nsh.dev" }]]);
await app.waitFor("https://nsh.dev");
```

## Rust

The decoder works on any grayscale image, such as the luminance plane of a camera frame:

```rust
use nsh_scanner::{BarcodeFormat, Decoder, DecoderOptions, LumaImage, Region, Rotation};

let frame = vec![128u8; 1280 * 720];
let image = LumaImage::new(&frame, 1280, 720)?.rotated(Rotation::Clockwise90);
let mut options = DecoderOptions::default();
options.formats = vec![BarcodeFormat::QrCode, BarcodeFormat::Ean13];
options.region = Region::new(0.1, 0.3, 0.8, 0.4);
let codes = Decoder::new(options).decode(&image);
```

See the [API documentation](https://docs.rs/nsh-scanner).

## Versions

`nsh-scanner` exposes `nsh-core`'s types, so each minor version follows one NSH minor version:

| nsh-scanner | NSH (`nsh-core`) | Rust |
|---|---|---|
| 0.1 | 0.9 | 1.97 (`nsh-core`'s) |

## Developing

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
android/build.sh --check     # the committed jar is built from android/java
```

and in `examples/scan-demo`: `nsh check`, `nsh build`, `nsh test`.

NSH packages Java as jars, never sources, so `android/nsh-scanner.jar` is committed. After changing
`android/java`, run `android/build.sh` and commit the jar with the sources. It needs the JDK of the major version in
`android/.java-version` and the SDK's API 35 platform and build tools; it also checks that the Java native methods
match those `src/android.rs` registers.

The design decisions are in [`docs/adr`](docs/adr).

## License

[Apache-2.0](LICENSE)
