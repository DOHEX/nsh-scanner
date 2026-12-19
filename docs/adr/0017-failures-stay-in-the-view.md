# The scanner's failures stay in its view; the app does not end for them

A scanner is one screen of an app, so what fails in it is reported to that screen (`onError`, an empty view, a log
line), and the app goes on. The library does not panic where the platform or rxing fails:

- A view whose decoding thread the system did not start, on Android or iOS, gets an empty view and an `onError` of
  `EIO`, since the camera would have nothing to read its frames.
- A panic in rxing's readers finds no code in that image. The decoder logs it and makes its readers anew, since they
  may be left in any state, and the next frame is read as usual.
- A call from the camera (a frame, a change of how the view shows frames) catches any panic before it returns to Java
  or AVFoundation (`catch_unwind`), so none unwinds across the boundary, and logs it.
- A lock that a panic poisoned holds plain data (the pipeline's frames and counters, the throttle's count, the fake
  camera's state), so it is taken as it is (`unwrap_or_else(|e| e.into_inner())`) rather than failing every frame
  after.
- On Android, when the permission's state cannot be read, `Scanner.access()` says `"notDetermined"`: there is a
  camera, and asking tells what the user allows.
- An error the view knows as it is made (no camera here, `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`) is sent from a task,
  after the element is in place, where its handler hears it. The fake camera ([0008](0008-headless-fake-camera.md))
  tells its events the same way.

Errors of a camera that runs are [0009](0009-camera-controls.md)'s and [0011](0011-ios-camera.md)'s: the camera stays
closed until the app runs it again or changes `facing`, which may pick a camera that is there.

## Considered Options

- Panicking (`expect`) where the platform fails: the app would end for a failure of one screen it cannot handle.
  Android's empty view itself still does, when Android cannot make a plain `View` (#23).
