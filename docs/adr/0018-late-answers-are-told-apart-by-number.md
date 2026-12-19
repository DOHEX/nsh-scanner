# Late answers are told apart by number, not cancelled

The camera's work answers later than the decision that asked for it. The user answers the permission prompt after
the element stopped the camera. A session opens on its queue after the element closed it. Frames of one start arrive
after the next start, a tap's focus ends after a newer tap, and a measurement answers after a newer layout. So each
of these is numbered: the element's starts and stops (Android's `starts`, iOS's `runs`), the camera's opens and
closes (iOS's `starts`, the frame delegate's `start`), the pipeline's starts, stops and pauses (`session`), the taps
that focus (`focusing`), the scan area's measurements (`asked`) and the scan areas themselves (`areas`). The work
carries the number it was asked under, and what comes back under an older one is dropped. A permission answered
after a stop starts nothing, and a frame of an earlier start is not read. A session that opened for an open taken
back since is stopped at once, and a scan area leaving clears only itself, not the one that came after it.

## Considered Options

- Cancelling the work: the system's permission prompt and AVFoundation's `startRunning`, which blocks on its queue,
  cannot be called back once they began, and each would need its own way to cancel. A number is one check, the same
  on both platforms and in the pipeline.
