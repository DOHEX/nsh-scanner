# The iOS camera is an AVFoundation session in Rust

On iOS `ScannerView` is the crate's own native component, written in Rust with the `objc2` bindings
(`src/ios.rs`), as [0001](0001-platform-camera-with-rust-decoding.md) planned: one `AVCaptureSession` per element,
its frames shown by an `AVCaptureVideoPreviewLayer` (`resizeAspectFill`, as Android's preview covers its view) and
read by an `AVCaptureVideoDataOutput` whose delegate offers them to the same [`Pipeline`](../../src/pipeline.rs) as
Android's. The contract is Android's: the same props, `onReady` with `{ torch, maxZoom }` at the first frame of each
start, the same error codes, the same pause that holds a frame ([0006](0006-paused-holds-the-frame.md)), the same
controls ([0009](0009-camera-controls.md)).

The frames are `420f` (full-range biplanar YCbCr, which `Picture` turns into the held frame's colors) at 1280 × 720,
the size 0001 reads at. The data output's connection stands them upright for the phone held upright and never
mirrors them, once, when the session is configured; the turn the interface adds (a quarter one way for the back
camera, the other way for the front one, which looks the other way) goes to Rust with each frame, and the front
camera's mirror as Android's does. So a frame held while the phone turns is turned as on Android, by the
difference of two turns, not configured anew. The preview layer's connection follows the interface's orientation
and mirrors the front camera by itself.

The permission is `AVCaptureDevice`'s, asked when the element first runs the camera. A missing
`NSCameraUsageDescription` would end the app when it asks, so the element reports `ERR_PERMISSION_UNDECLARED`
instead and `Scanner.access()` says `"undeclared"`. The crate's metadata (`[package.metadata.nsh.ios.infoPlist]`)
adds the key to the apps `nsh` builds; an app words its own in `nsh.json`.

## Considered Options

- Swift or Objective-C beside the crate, as Android's Java: NSH packages no Swift for crates, and the `objc2`
  bindings reach every API needed, so the crate stays one language on iOS and builds with Cargo alone.
- `AVCaptureMetadataOutput`: refused by 0001.
- The virtual multi-camera devices (`builtInTripleCamera`, `builtInDualWideCamera`), which switch to the
  ultra-wide lens for codes closer than the wide lens focuses: their zoom 1 is the ultra-wide's, so `zoom` and
  `maxZoom` would mean something else than on Android. The wide-angle camera for now; on recent Pro iPhones a code
  must be some 15 cm away, or zoomed.
- Turning the frames with the interface (the data output connection's orientation set at each turn): a held frame
  would stand another way than the turn Rust has for it, and each turn would reconfigure the output.
- Stopping the session while paused: the camera would start again at the end of the pause, a second later;
  Android's stays open too. The preview runs under the held frame, and frames are not offered meanwhile.

## Consequences

- The preview is the session's 1280 × 720, a little softer than Android's (up to 1920 on its longer side).
- `maxZoom` is the format's `videoMaxZoomFactor`, at most 10: past that a digital zoom only blurs codes.
- An interruption by another app's camera, or by another app beside this one on an iPad, is `EBUSY`; the system's
  heat or power is `EIO`. Both keep the camera closed until `active` turns true again or the app comes back from the
  background, as an error does on Android, rather than AVFoundation resuming it unseen.
- There is no camera in the simulator, nor on Mac Catalyst (NSH's development host is not entitled to one):
  `Scanner.available()` is false and the view reports `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`.
- The arithmetic of turns and of the held frame's drawing is in `src/orientation.rs`, tested on every host. The
  rest compiles for iOS in CI (`cargo clippy --target aarch64-apple-ios`) but, like Android's torch and front
  camera, is verified only on a device.
