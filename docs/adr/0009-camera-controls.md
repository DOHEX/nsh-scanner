# The camera's controls are props, and `onReady` tells what the camera has

Scanning apps commonly offer a torch for dark places, a zoom for small or distant codes, the front camera, and a tap
to focus. They are `ScannerView` props, as [0004](0004-what-tsx-can-set.md) planned: `torch`, `zoom`, `facing`
(`"back"` or `"front"`) and `tapToFocus`. The buttons for them are the app's, as everything drawn over the camera is
([0005](0005-unstyled-view-with-scan-area.md)).

Devices differ in what they have, so `onReady`, sent at each camera start, tells it: `{ torch, maxZoom }`. A prop
asking for what the camera lacks does no harm: the torch stays off, the zoom is kept between 1 and `maxZoom`. Only a
missing camera is an error: `facing: "front"` on a device without one sends `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`,
as a missing back camera does, and changing `facing` tries again. A change of `facing` restarts the camera, with
`onReady` again and every code new.

The front camera's preview is a mirror image, as the camera's framework shows it and as people expect of a selfie
camera. Its frames are read as the sensor stores them, unmirrored, since a mirrored code does not read; the frame
goes to Rust with word that the view mirrors it, and the codes are placed where the mirror image shows them, so
highlights line up. The frame held by a pause is drawn mirrored the same way.

On Android the torch is `FLASH_MODE_TORCH` in the preview's request. The zoom is `CONTROL_ZOOM_RATIO` from API 30,
else a centered `SCALER_CROP_REGION`; it applies to the frames read as well as the preview. A tap on the view, which
reaches the camera only where the app's views over it do not take it, focuses (and meters, where the camera can) on
that spot with `CONTROL_AF_MODE_AUTO` and a trigger, then after 4 seconds goes back to the continuous focus the
library chooses. How the camera focuses stays the library's; the app decides only whether a tap may steer it.

## Considered Options

- Commands through a ref (`toggleTorch()`, `setZoom()`): [0004](0004-what-tsx-can-set.md) keeps the view to props
  and events, and a prop survives a camera restart where a command would be lost.
- A separate capability query (`Scanner.capabilities()`): what a camera has is known only once it opens, and which
  camera depends on the view's `facing`; `onReady` comes at that moment, for that camera.
- Unmirroring the front camera's preview: what people see would not move the way they do, and every other camera app
  mirrors.
- `onError` for a torch or zoom the camera lacks: an app would have to handle errors for a button it shows anyway on
  most devices; `onReady` lets it hide the button instead.

## Consequences

- `ScannerViewEvent::Ready` carries `torch` and `max_zoom`; Rust listeners that matched a unit variant change.
- The fake camera has a `device` method for what the camera can do, so headless tests can cover both kinds of device.
- The controls are tested on the emulator only for what does not need a real camera's hardware (the turns, the mirror,
  the zoom's crop, the area a tap focuses on); the torch, the zoom's effect on reading and the front camera need a
  device.
