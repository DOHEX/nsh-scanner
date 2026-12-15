# Web BarcodeDetector names, with `points` instead of `cornerPoints`

Formats are named as the web's `BarcodeDetector` names them (`qr_code`, `ean_13`), and a code has `rawValue`,
`format` and `boundingBox` as there, so apps and developers who know that API read ours. Where it says
`cornerPoints`, we say `points`: rxing gives a 2D code's corners but only the two ends of the line it read across a
linear code, which are no corners, and an app drawing four corners from them would draw a line.

A 2D code's points are always its four corners, clockwise from the one nearest the top-left, as the web's
`cornerPoints` are. rxing gives them in an order of each format's own (a QR code's in a Z, an Aztec code's from the
top-right), a PDF417 code's with four more inside, and, for a PDF417 code it read turned, in the turned pixels; the
library turns those back and orders the corners, so an app joining them draws the code's outline, whatever the
format and the turn.
