# Headless runs scan with a fake camera

`nsh test` runs apps headless, where there is no camera. Before, `ScannerView` reported
`ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` there: an app could test its permission screens, not what it does with a code.
The crate registers an NSH fake, `"nsh-scanner/camera"` (`Registry::fake`), which the headless driver installs before
the app starts and a test calls by name (`app.fake`), as `nsh-extra/speech` does for the microphone. `ScannerView`
runs on it, and `Scanner` answers from it.

The fake stands for the view's contract, not for a camera. The test gives codes placed in the view's points (or
none, the middle of the part read), and the view tells them as on a device: a new code once, in its formats and its
scan area; a pause holding what the camera saw last; every code new after a pause or a start; `onReady` at each
start. It keeps no time: a code leaves view when the test leaves it out, not after a second. A turn of the paused
view is the test's to tell (`layout`), with the codes placed anew, since the fake has no frame to place them in.

It starts as a device whose user allowed the camera, so headless runs scan by default; a test of the other cases
sets `access` and `answer`, or stands in for `Scanner` with `open`'s `modules`.

## Considered Options

- A Rust backend hook only (`set_backend`, as nsh-extra's camera has): reaches Rust tests, not the TSX tests of
  `nsh test`, where apps test their screens.
- Stand-ins for `Scanner` through `open`'s `modules`: they replace the module's functions, not a view's events.
- Feeding images to the real pipeline: tests would hang on what the decoder reads and on the frame's geometry, not
  on what the app does with codes.
- Starting the fake without access, so headless runs report no camera as before: every app's tests would set it up
  first, where NSH's other fakes start as a device that goes along.
