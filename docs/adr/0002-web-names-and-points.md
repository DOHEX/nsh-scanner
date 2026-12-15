# Web BarcodeDetector names, with `points` instead of `cornerPoints`

Formats are named as the web's `BarcodeDetector` names them (`qr_code`, `ean_13`), and a code has `rawValue`,
`format` and `boundingBox` as there, so apps and developers who know that API read ours. Where it says
`cornerPoints`, we say `points`: rxing gives a 2D code's corners but only the two ends of the line it read across a
linear code, which are no corners, and an app drawing four corners from them would draw a line.
