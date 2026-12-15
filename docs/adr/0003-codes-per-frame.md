# One linear code and up to four 2D codes per frame

Each frame is read for one linear code in the image as it is, then for 2D codes one at a time, each blanked out with
its own mean gray once read, up to four. Apps need several codes in view to choose by content (a payment app's code
beside another's at a till, a poster with several), and the extra reads only happen in frames where a code was found.
`codes` is an array for the same reason, as the web's is; turning it into one code later would break apps.

## Considered Options

- rxing's `GenericMultipleBarcodeReader`: its de-duplication drops the linear code when a linear code is read before
  a QR code in the same image.
- Several linear codes per frame: a scan frame for barcodes is narrow, so users aim at one, and blanking a code moves
  the per-row thresholds the linear readers use. Before adding it, add a fixture with an EAN and a Code 128 side by
  side.
