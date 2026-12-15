# TSX sets only what the product decides

A prop is offered to TSX only when its value depends on the product (`active`, `paused`, `formats`, the scan area,
`torch`, `zoom`, `facing` and whether a tap focuses: [0009](0009-camera-controls.md)); what depends on the device or
the decoder is the library's (resolution, frame rate, how the camera focuses and exposes, the decoding effort, how
long a code must be gone to be new, how many codes a frame reads).
Adding an optional prop later breaks nothing, removing one breaks apps, so the list starts short. Rust callers who
need more use `Decoder` and `DecoderOptions` directly.

The view has props and events only, no commands through a ref: the camera runs while `active` is true and the app is
not in the background (an inactive app, under a system dialog, keeps it running).

## Consequences

- Live frames are always decoded with `Effort::Fast`, a held frame and (later) a still image with
  `Effort::Thorough`.
- Styled frames, hint texts, sounds and vibration are not the library's; the README gives recipes.
- Per-frame tracking of codes (appear, move, disappear) and raw bytes are left out until an app needs them.
