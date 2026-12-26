# Keep a camera run, its device and a pause distinct

[0023](0023-camera-capture-via-nsh-camera-kit.md) lets the camera kit manage
capture. The scanner also needs to know when a run ends. If the kit alone
reopens a camera after the app returns, the scanner can still count the last
code as seen and the app misses the new camera's capabilities.

## Decision

The view stops the session on entering the background and starts it on
return if still active. Each run owns its frame and error subscriptions,
the first error it reports and the pending ready event. A start can both
return an error and publish it through the session. The app hears it once.
An inactive app under a system prompt keeps its run.

The run owns the asynchronous pause or resume operation. When it finishes,
the scanner checks the latest request again. The same check runs when a
system interruption ends. This keeps a late pause from overriding a resume
and lets a camera started while paused wait to report ready.

Stopping leaves a frame available to pause. Selecting another device
invalidates that history, including a frame still being read for an earlier
pause. An existing pause keeps its own results until the app releases it.

This updates the held-frame rule of [0006](0006-paused-holds-the-frame.md).
The paused view reports codes independently of the live history. Within the
frame it uses [0014](0014-bytes-gs1-and-sequence.md)'s identity of format
and bytes, keeping the first position for each identity across layout changes.
The standalone decoder still reports individual detections.
