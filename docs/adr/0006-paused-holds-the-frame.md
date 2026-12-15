# `paused` holds the frame, and `onPaused` reads the frame held

`paused` keeps the camera open but stops its repeating request, so the preview stays on its last frame and resumes
at once; after it every code is new again. It exists because a code that stays in view is never reported twice: an
app showing a dialog over the camera could otherwise not scan the same code after the dialog closes. It also freezes
the picture while the user picks one of several codes.

`onScan`'s codes are a few frames older than the frame the preview stops on (the event's trip to TSX, the prop's
trip back, and the frames in flight in the camera), so drawing over the held frame from them is visibly off when the
phone moves. So once the camera has no capture in flight, the library reads the frame it holds, thoroughly and
without de-duplication, and reports all its codes, none perhaps, in `onPaused`. Every capture goes to both the
preview and the analysis, so the analysis keeps the latest frame for this.

Back from the background while paused, the view shows the frame it held (a snapshot of the preview), not a new
picture of the camera, and `onPaused` is not told again.

## Considered Options

- Stopping the camera on its own thread as soon as a code is read: shortens the gap but cannot close it, and makes
  the library decide when to pause, which is the app's choice.
- Reopening the camera after the background and holding once exposure and focus settle: shows a picture the user
  never saw.
