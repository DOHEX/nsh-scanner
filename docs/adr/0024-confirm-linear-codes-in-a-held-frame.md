# Two scan lines must agree on a linear code in a held frame

This changes the held-frame rule in [0012](0012-linear-codes-in-two-frames.md).
A pause has only one frame to read. The first line rxing can decode sometimes gives a plausible number
even on a picture without a code. A UPC-A check digit also passed on three wrong numbers in
[#17](https://github.com/DOHEX/nsh-scanner/issues/17).

## Decision

For `onPaused`, read a linear code again with its scan line blanked out. Use the row or column in the
cropped image, before placing the points in the view. If the two reads disagree, blank the second line
too and try once more. Keep the first result whose format and bytes another line confirms, including
its original points. Without a match, omit the linear code. This caps the work at three linear reads
and leaves the original frame intact for 2D codes. `onPausedLayout` reuses the confirmed results.

Live frames still use two consecutive frames. The standalone Rust `Decoder` still reports what it reads
on a single image, even at `Effort::Thorough`.

## Considered options

- Requiring a previous live detection would discard codes first found on pause, including vertical codes
  that the live reader skips.
- Stopping at two lines loses a good code if the first line is wrong. On ZXing's `upca-1/4.png`, the first
  line gives 070097026788 and the next two give 070097025088.
- Partitioning the image into odd and even rows missed `ean13-3/23.png`. The third read recovers it.
- Confirmation within rxing could avoid repeated work. Its current EAN and UPC readers have no such option.

## Consequences

A narrow or damaged code readable on just one line can disappear on pause. Confirmation costs extra
work only when the held frame yields a linear code. With rxing 0.9.4 and all linear formats enabled,
the [benchmark](../../bench/README.md)'s 93 images without codes gave 18 false positives on the first
read and none after confirmation. Of the three UPC-A misreads in #17, two read correctly and one
(`upca-3/16.png`) yielded no confirmed code. All 55 EAN-13 and 7 Code 128 photos in the repository
still read correctly with their respective formats enabled.
