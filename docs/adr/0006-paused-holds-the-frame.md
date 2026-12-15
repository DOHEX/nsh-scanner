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

Turned with the display while paused, the view shows the held frame upright again, as the preview would show it, and
its codes move with it. The library keeps them in the frame's pixels and places them anew, without reading the
frame again, and tells them in a second event, `onPausedLayout`, so `onPaused` stays once for each pause: an app
opening a result in `onPaused` opens it once, and an app drawing over the frame moves its drawing in
`onPausedLayout`.

`paused` is what the view shows and `active` whether the camera runs; the two are set apart, in either order. The
frames kept for a pause outlast a stop of the camera, so a pause while it is stopped holds its last frame, and an
app setting both in one update holds the frame whichever the view applies first. A pause numbers itself apart from
the camera's starts and stops: one the camera stops or starts right after still shows its frame and tells its
codes, once. Only a view that never had a frame holds none and tells no codes.

## Considered Options

- Holding the preview's last frame and reading it: the preview's resolution, but the frame is often not one with
  the codes in it (above).
- Copying the preview's frame as the pause starts, so the frames in flight do not show: shortens the gap by those
  frames but leaves the round trip.
- Stopping the camera on its own thread as soon as a code is read: shortens the gap but cannot close it, and makes
  the library decide when to pause, which is the app's choice.
- Reopening the camera after the background and holding once exposure and focus settle: shows a picture the user
  never saw.
- One prop, `camera: "running" | "held" | "off"`, instead of `active` and `paused`: no combination to define, but
  no way to hold a frame with the camera closed, which an app showing a result over the held frame may want.
- Dropping the frames kept when the camera stops, so a pause while it is stopped holds none: the outcome of
  setting both props at once would hang on the order the view applies them.
- Telling `onPaused` again when the view turns: one event, but no longer once for each pause, so an app opening a
  result in it opens it again on a turn.
- Reading the held frame again after a turn: the scan area moved with the layout, so the codes told could change
  while the user chooses among them.
