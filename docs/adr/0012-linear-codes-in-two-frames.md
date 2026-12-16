# A linear code comes into view once two frames in a row read it

A linear code carries one check digit at most (EAN-13, EAN-8, UPC-A and UPC-E a mod-10 one, Code 128 a mod-103 one),
and rxing's linear readers, ZXing's Java ones, take the first row of the image that decodes. Stripes that are no code,
such as a wooden desk's grain, a fabric or a grille, then read now and then as a short code in one frame: about one in
ten bar patterns that fit EAN-8's or UPC-E's shape passes its check digit. A 2D code's error correction does not let
such stripes through. So the pipeline ([`Seen`](../../src/pipeline.rs)) tells a linear code only when the frame
read before also read it, same format and text; a 2D code it tells at once, as before. A code in view stays in view
through a frame that misses it, as [0003](0003-codes-per-frame.md)'s one second says.

What the decoder reads stays the library's ([0004](0004-what-tsx-can-set.md)): no prop sets it.

## Considered Options

- Several rows of one frame agreeing (zxing-cpp's `minLineCount`, 2 for linear codes): rxing's EAN and UPC readers
  have no such option, and a patch to them would be a fork of rxing. Two frames cost a frame's time instead.
- Two reads within a time (half a second) rather than two frames in a row: stripes read at 30 frames a second pass that
  often.
- Leaving it to apps (fewer formats): every app that reads EAN or UPC codes would see stray codes on wood.

## Consequences

- A linear code is told a frame later, some 30 ms at 30 frames a second, more while the decoder is slow.
- A frame held by a pause is read once, thoroughly, and tells all the codes it reads, linear ones included.
- `Decoder` used directly reads one image at a time and tells what it reads: the confirmation is the view's.
