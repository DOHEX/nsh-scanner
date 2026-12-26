# The caller chooses whether Code 39 uses Full ASCII

A Code 39 label with the symbols `+A` can mean those two characters or the letter `a`.
There is no marker to tell the scanner which reading the issuer intended. Even if every pair is valid,
automatic conversion could silently change an existing identifier.

## Decision

Keep the single `code_39` format ([0002](0002-web-names-and-points.md)). The app knows its labels, so
[0004](0004-what-tsx-can-set.md) permits a `code39Extended` switch on `ScannerView`. It defaults to false,
as does `DecoderOptions::code39_extended` in Rust. The switch does not select a format or enable a feature.

When enabled, interpret each Code 39 result as Full ASCII. A missing or invalid partner for `$`, `%`, `/`
or `+` rejects that code. Falling back to the literal text would mix two interpretations in one scan.
Other formats keep their normal readings. This is a failed read, so the view emits no camera error.

rxing 0.9.4's multi-format reader has no hint for the extended mode of its Code 39 reader. It retains
all the symbols, so we can convert them without another image scan. Derive the text and bytes together
before [deduplication](0014-bytes-gs1-and-sequence.md) and [held-frame confirmation](0024-confirm-linear-codes-in-a-held-frame.md).
The [fake](0008-headless-fake-camera.md) accepts decoded values, including literal text such as `+A`
that an extended label can itself encode. Running conversion on those values again would corrupt them.

## Alternatives

- A second format would let a caller request both readings of the same bars. Neither reading has priority.
- A utility called by the app would leave confirmation and deduplication working on the encoded symbols.
- A fork of rxing would duplicate maintenance for a conversion we can perform locally. If rxing exposes
  the option later, the decoder can use it behind the same public API.
