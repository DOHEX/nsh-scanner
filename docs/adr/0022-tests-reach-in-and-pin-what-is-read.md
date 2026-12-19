# Tests reach into the camera's class, and pin how many photos the decoder reads

The Android camera's tests (`android/test`) read and set `ScannerCamera`'s private fields and call its private
methods by name, through reflection (`Peek`), as its own threads would. The library carries no way in for them.

`tests/decode.rs` pins, for each set of ZXing's photos, the least the decoder reads: what it read when the test was
written, so a change that reads fewer fails. When the decoder reads more, the least is raised. ZXing's own decoder,
upright and trying harder, reads qrcode-4 36 of 48, qrcode-5 19 of 19, ean13-3 55 of 55 and code128-1 7 of 7.

## Considered Options

- Test hooks in `ScannerCamera`: the AAR every app ships would carry them.
- Asserting every photo reads: rxing misses some of ZXing's photos (ADR 0014's `qrcode-4/09.png`, #24), so the test
  would fail until rxing reads them.
