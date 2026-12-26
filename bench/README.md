# nsh-scanner-bench

How many codes nsh-scanner's decoder (rxing) reads in sets of photos, format by format, and how many it reads
wrongly; beside zxing-cpp's with the `zxing-cpp` feature. ADR 0015 rests on it.

It is not part of the published crate, nor of its CI: zxing-cpp's `bundled` build needs CMake and a C++ compiler.

```sh
git clone --depth 1 --branch v3.2.2 https://github.com/zxing-cpp/zxing-cpp   # test/samples
git clone --depth 1 https://github.com/zxing/zxing                           # core/src/test/resources/blackbox
cd bench
cargo run --release --features zxing-cpp -- \
    ../../zxing-cpp/test/samples ../../zxing/core/src/test/resources/blackbox
```

`--sets` adds a table per set. `SHOW=<format>` (`qr_code`, `upc_a`, or `none` for the sets without a code) prints,
to stderr, each image of that format where a reader missed a code or read one it does not hold.

## How it counts

- An image's codes are in the file beside it, as zxing-cpp's test runner reads them: `name.toml` (`Format`, and
  `TextPlain`, `TextEscaped` or `TextHex` for each `[[symbol]]`), else `name.txt` (the text), else `name.bin`
  (ZXing's: the text, a character for each byte), each looked for after cutting the name at its last `-`, `_` or `!`
  too. The `.toml` files are read as loosely as zxing-cpp's own reader reads them: control characters in strings (a
  GS1 code's GS) and keys without a value. Sets named `none-*` or `falsepositives-*` hold no code. A code is
  read when a code the reader read has its format and its text (or its bytes, for `TextHex`); a code read that matches
  none is *wrong*: misread, or a code the image does not hold.
- The images are read upright, as a camera's frames are, for their set's format only (`multi-*` and the sets without a
  code for every format). `Fast` and `Thorough` measure the standalone `Decoder`. The view additionally confirms
  linear codes across two live frames or two scan lines in a held frame (ADRs 0012 and 0024). For zxing-cpp,
  `Fast` disables `tryHarder`, `tryRotate` and `tryInvert`, and `Thorough` enables all three. Other options keep
  their defaults (`tryDownscale` on).
- The decoders write a few texts apart, which are not counted as wrong: a UPC-A code's 12 digits or 13 (a 0 first), a
  UPC-E code's 8 digits or the UPC-A or EAN-13 they stand for, a Codabar code with its start and stop characters or
  without.
- Left out: sets of formats nsh-scanner does not read, EAN add-ons and extended Code 39 sets (`*ext*`), and ZXing's
  Macro PDF417 set (`pdf417-4`), whose images each hold a part of one text, and ZXing's multi sets, which tell no
  codes per image.
- `test/samples` is zxing-cpp's own regression set, grown from images it once read wrongly: it favours zxing-cpp.
  ZXing's blackbox images are those rxing's readers were ported against. Both are photos, mostly taken with phones.
- The times are of single images, mostly under 1 megapixel, on one core: compare them within a row only.

## Live frames: `examples/bench.rs`

The crate's `bench` example times the decoder on a camera's frames rather than on photo sets: a phone's 720 × 1280
portrait view stored as the back camera stores it (1280 × 720, upright after a quarter turn clockwise), holding a
photo of a code from `tests/fixtures/zxing`, scaled, on a textured background, and frames with no code, which are
most of a scan's frames. It needs only the repository:

```sh
cargo run --release --example bench --features linear

# On an Android device (aarch64), with the NDK's linker for the target:
cargo build --release --example bench --features linear --target aarch64-linux-android
adb push target/aarch64-linux-android/release/examples/bench tests/fixtures/zxing /data/local/tmp/
adb shell /data/local/tmp/bench /data/local/tmp/zxing
```

## Results, 2026-12-17

nsh-scanner at `337df07` (rxing 0.9.4), zxing-cpp crate 0.5.6 (zxing-cpp 3.2.2, samples at `16f1d28`), ZXing at
`e8af143`; Intel Core i7-14650HX, macOS, Rust 1.100.1, release build.

### Fast (live frames)

| format | codes | rxing read | rxing wrong | zxing-cpp read | zxing-cpp wrong |
|---|---:|---:|---:|---:|---:|
| (no code, 93 images) | 0 | - | 2 | - | 0 |
| aztec | 88 | 41 (47%) | 1 | 86 (98%) | 1 |
| codabar | 26 | 22 (85%) | 0 | 24 (92%) | 0 |
| code_128 | 71 | 64 (90%) | 0 | 66 (93%) | 0 |
| code_39 | 32 | 30 (94%) | 4 | 29 (91%) | 0 |
| code_93 | 6 | 6 (100%) | 0 | 6 (100%) | 0 |
| data_matrix | 156 | 134 (86%) | 1 | 150 (96%) | 0 |
| ean_13 | 217 | 128 (59%) | 0 | 125 (58%) | 0 |
| ean_8 | 17 | 16 (94%) | 0 | 17 (100%) | 0 |
| itf | 48 | 43 (90%) | 0 | 47 (98%) | 0 |
| pdf417 | 122 | 112 (92%) | 1 | 114 (93%) | 1 |
| qr_code | 324 | 290 (90%) | 1 | 294 (91%) | 1 |
| upc_a | 237 | 112 (47%) | 0 | 110 (46%) | 0 |
| upc_e | 84 | 57 (68%) | 1 | 55 (65%) | 0 |
| **all formats** | 1428 | 1055 (74%) | 9 | 1123 (79%) | 3 |

### Thorough (single image)

| format | codes | rxing read | rxing wrong | zxing-cpp read | zxing-cpp wrong |
|---|---:|---:|---:|---:|---:|
| (no code, 93 images) | 0 | - | 18 | - | 0 |
| aztec | 88 | 42 (48%) | 1 | 87 (99%) | 1 |
| data_matrix | 156 | 136 (87%) | 1 | 151 (97%) | 0 |
| qr_code | 324 | 292 (90%) | 1 | 297 (92%) | 1 |
| upc_a | 237 | 145 (61%) | 3 | 143 (60%) | 0 |
| **all formats** | 1428 | 1138 (80%) | 14 | 1209 (85%) | 12 |

The other formats read within two codes of each other, or as in `Fast`.

### By where the images come from (codes of one format per set)

| effort | images | codes | rxing read | rxing wrong | zxing-cpp read | zxing-cpp wrong |
|---|---|---:|---:|---:|---:|---:|
| Fast | zxing-cpp's | 592 | 421 (71%) | 6 | 477 (81%) | 1 |
| Fast | ZXing's | 836 | 634 (76%) | 3 | 646 (77%) | 2 |
| Thorough | zxing-cpp's | 592 | 458 (77%) | 6 | 516 (87%) | 2 |
| Thorough | ZXing's | 836 | 680 (81%) | 8 | 693 (83%) | 10 |

### What the differences are

- **Aztec** is most of the gap: rxing 0.9.4 misses most of ZXing's `aztec-2` (5 of 22) and zxing-cpp's (2 of 16),
  as rxing-core/rxing#116 reported. Its fix is on rxing's main branch, for 0.10.0.
- **Data Matrix**: rxing misses 12 of 29 in zxing-cpp's `datamatrix-3` and all 5 of `datamatrix-5`; on ZXing's sets
  the two read the same.
- **Codes where there are none**: in the 93 images without a code, read for every format, rxing reads 2 codes
  quickly and 18 thoroughly, all short linear ones (UPC-E, EAN-8, an EAN-13, a Code 39); zxing-cpp none, as it
  takes a linear code only when two lines across it read it (`minLineCount`). The view now requires agreement
  across two frames for `onScan` and across two lines for `onPaused`
  ([ADR 0024](../docs/adr/0024-confirm-linear-codes-in-a-held-frame.md)).
- **Misread numbers**: thoroughly, rxing reads 3 UPC-A codes as other numbers whose check digit passes
  (`070097025088` as `070097026788`).
- **Extended Code 39**: the benchmark uses standard Code 39, so `12+A+B` stays literal. zxing-cpp
  decodes it as `12ab`. Apps can now opt into [Full ASCII](../README.md#code-39-full-ascii).
- **Several codes in one image** (zxing-cpp's `multi-1`, 28 codes in 9 images): rxing reads 16 quickly, zxing-cpp
  22; nsh-scanner reads one linear code and four 2D codes in a frame at most (ADR 0003).
- **QR codes, PDF417 and the linear codes** read about as well with either; rxing reads some of ZXing's PDF417 sets
  better.
- **Time**: on images without a code, rxing takes about 5 times zxing-cpp's quickly and 10 times thoroughly.
