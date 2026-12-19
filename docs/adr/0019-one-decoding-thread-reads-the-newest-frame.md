# One decoding thread per view reads the newest frame

Each view has one decoding thread ([`Pipeline`](../../src/pipeline.rs)). The camera's thread offers it every frame:
the frame's scan area is cut out and stood upright as it is copied, and it replaces a frame the decoder has not read
yet. So the decoder always reads the newest frame, and a slow decode costs frames, never latency. The copy is made
outside the pipeline's lock, so the decoder takes the frame before while this one is copied, and buffers go back to
the pipeline for the next frames rather than being allocated anew.

Every frame is also kept whole, in color, for a pause to hold ([0006](0006-paused-holds-the-frame.md)). Its chroma
is kept as the camera gives it, one U and one V sample for each 2 × 2 pixels, a pixel stride apart in rows a row
stride apart, so one copy serves both platforms: Android's `YUV_420_888` planes 1 and 2 as they are, and iOS's
biplanar plane 1 as U with V the same plane a byte on. The held picture is turned to RGBA as full-range BT.601,
which both cameras give (Android's JFIF, iOS's `420f`), with its coefficients 1.402, 0.344136, 0.714136 and 1.772 in
16 fractional bits.

A pause holds the frame codes were read in if they were read within the last 500 ms (`LATELY`), else the newest
frame. Half a second is longer than an app takes to pause for a code it was told of, and short enough that the frame
held is not far back from what the user sees.

## Considered Options

- Reading every frame, in a queue: when the decoder is slower than the camera, the queue grows and the codes told
  fall further behind what is in view.
