# `paused` holds a frame the scanner read, and `onPaused` reads it again

`paused` keeps the camera open but stops its repeating request, and resumes at once; after it every code is new
again. It exists because a code that stays in view is never reported twice: an app showing a dialog over the camera
could otherwise not scan the same code after the dialog closes. It also freezes the picture while the user picks one
of several codes.

The frame held is not the preview's last frame but one the scanner read: the newest frame codes were read in, if
that was in the last half second, else the newest frame read. Every frame is copied whole, in color, for this (about
1.4 MB at 1280 × 720, into reused buffers). On a pause the library shows that frame's picture over the preview, then
reads it again, thoroughly and without de-duplication, and reports all its codes, none perhaps, in `onPaused`, placed
where the picture shows them. It shows at the analysis' resolution (up to 1280 pixels on the longer side), a little
softer than the preview.

Holding the preview's last frame and reading it once no capture was in flight was tried first. On a fast pan it held
a frame about 165 ms (five frames in flight after `stopRepeating`) plus the event's round trip after the one `onScan`
told of: on a device, 9 of 19 held frames had no readable code left in the scan area (moved out or blurred), so an
app drew its highlights from `onScan`'s codes, far from where the held frame showed them. ZXing's Android app and
Flutter's `mobile_scanner` (`returnImage`) also show the decoded frame itself.

Back from the background while paused, the view shows the frame it held, not a new picture of the camera, and
`onPaused` is not told again.

## Considered Options

- Holding the preview's last frame and reading it: the preview's resolution, but the frame is often not one with
  the codes in it (above).
- Copying the preview's frame as the pause starts, so the frames in flight do not show: shortens the gap by those
  frames but leaves the round trip.
- Stopping the camera on its own thread as soon as a code is read: shortens the gap but cannot close it, and makes
  the library decide when to pause, which is the app's choice.
- Reopening the camera after the background and holding once exposure and focus settle: shows a picture the user
  never saw.
