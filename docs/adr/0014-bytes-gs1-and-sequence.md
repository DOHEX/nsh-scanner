# A code has its bytes, GS1 and sequence beside the web's fields

[0002](0002-web-names-and-points.md) gives a code the web's `rawValue`, `format` and `boundingBox`. The text is not all
a code holds, and what is missing an app cannot find again, since the library decodes:

- A QR code's bytes without a character set (ECI) are text in a set rxing guesses: UTF-8, Shift_JIS or ISO-8859-1.
  Binary content (a key, an ASN.1 structure, a compressed ticket) comes out as text that does not tell its bytes.
- A GS1-128 code reads as the Code 128 of the same digits, and without the FNC1 between its fields, so a batch number
  runs into the date after it.
- The Structured Append header of a QR code that holds a part of a content is left out, so the parts cannot be joined.

Other scanners were asked for the same: react-native-vision-camera's #2572, #2701, #2650 (Japan's medication QR codes,
in parts) and #3711 (driver's licenses), mobile_scanner's #1544. So `DetectedBarcode` has `bytes`, `gs1` and
`sequence` too.

**`bytes`** are what the code holds. rxing's QR reader ported from zxing-cpp gives them as the result's raw bytes,
whatever the code's segments (byte, numeric, alphanumeric, Kanji, mixed, with an ECI or without). Its older QR reader,
ported from Java's ZXing, gives the code's codewords there. `MultiUseMultiFormatReader` (and `MultiFormatReader`)
tries the older reader whenever the first reads nothing, and does not tell which read a code; no hint turns it off. So
the decoder tries the 2D readers itself, in a fixed order (QR codes with the first reader only, Data Matrix, Aztec,
PDF417), and every QR code's bytes are its raw bytes. The other formats' readers give their codewords there too, or
nothing, so their codes have their bytes from their text: without an ECI rxing reads each byte as a character
(ISO-8859-1), so a text of such characters is one byte each; with one, the text's UTF-8. rxing's symbology identifier
tells an ECI of QR codes and Data Matrix, and says none of Aztec and PDF417 codes whatever they declare. So an Aztec or
PDF417 code that declares UTF-8 but holds only ISO-8859-1's characters (`café`) has one byte for each, not its UTF-8,
and one in another set (Shift_JIS) has its text's UTF-8. The README's "Limits" says so. rxing keeps the bytes of Data Matrix and PDF417 codes while it reads them
(`ECIStringBuilder`) and drops them; keeping them is a change for rxing.

**`gs1`** is the symbology identifier's: `]C1` (GS1-128), `]Q3` and `]Q4` (QR), `]d2` and `]d5` (Data Matrix). rxing's
Aztec identifier does not tell it. EAN, UPC and ITF codes carry a GTIN but no application identifiers: they are not.
Code 128's reader is given `AssumeGs1`, so it tells an FNC1 between fields as a GS character, and starts the text with
`]C1`, which the decoder takes off.

**`sequence`** is QR's Structured Append: the code's index, the total and the content's parity.

Codes are told apart by their format and bytes ([0003](0003-codes-per-frame.md)): two binary codes may read as one
text.

## Considered Options

- A `contentType` (`text`, `binary`, `gs1`), as zxing-cpp has: "binary" is a guess at whether bytes are text, which an
  app that knows its own content makes better from `bytes`.
- The symbology identifier itself: few apps read it, and it can be added later; `gs1` is what they need of it.
- Parsed content (links, Wi-Fi, contacts, GS1's fields): an app's, as the crate builds rxing without its result
  parsing.
- Keeping the older QR reader after the first, its codes' bytes from their text: it reads one ZXing photo of the 56 the
  two read (`qrcode-4/09.png`), a code a live camera mostly reads in the next frame. But most frames hold no code, and
  on those it is a second QR read: a 1280 × 720 frame of noise took 13.2 ms with it and 7.2 ms without, a gray one
  1.3 ms and 0.9 ms (release build, an Intel Core i7-14650HX). Its codes' bytes would differ from the code's for a
  Shift_JIS text without an ECI, and it overflows on a GS1 QR code with a `%` (a panic in a debug build).
- Telling the older reader's results by whether their raw bytes match their text, through `MultiUseMultiFormatReader`:
  the match is rxing's character set rules (ECI, Shift_JIS, Kanji, mixed segments) written again, and a wrong guess
  would replace exact bytes unseen.
- The `BYTE_SEGMENTS` rxing tells: only a code's byte segments, so a mixed QR code loses its other segments and a Data
  Matrix code its ASCII.
- A `sequence` with an `id` rather than a `parity`, for Macro PDF417's file IDs: no reader the decoder uses tells them.

## Consequences

- TS that builds a `DetectedBarcode` (an app's tests) gives `bytes` and `gs1` too. The fake camera takes `bytes` as an
  array of numbers or a `Uint8Array`, which crosses `app.fake` as an object of its indices, and the text's UTF-8 when
  left out.
- A GS1-128 code's text has a GS between its fields, as GS1 QR codes' and Data Matrix's do.
- The decoder reads a few QR codes fewer than rxing's own dispatch does, and frames without a code faster.
  `tests/decode.rs` reads the photo only the older reader reads, so a rxing whose first reader reads it shows.
- The decoder dispatches the 2D readers as rxing does, and follows rxing's changes to its dispatch by hand. If rxing's
  results come to tell a code's bytes whatever reader read it, `MultiUseMultiFormatReader` can read the 2D codes again.
