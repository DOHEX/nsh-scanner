# Platform camera APIs with decoding in Rust

On Android the camera is Camera2 and every frame is decoded in Rust with rxing; on iOS it will be AVFoundation's
frames, decoded by the same Rust code. We do not use CameraX or ML Kit on Android: NSH packages Java without Gradle or
Maven, and ML Kit's scanner needs Google Play services, which many phones sold in China lack. We do not use
`AVCaptureMetadataOutput` on iOS either: one decoder gives both platforms the same formats, the same points and the
same limits, and the decoding is testable headless with image fixtures.

## Consequences

- The decoder's cost is ours: frames are analyzed at up to 1280 pixels on their longer side, and each format asked for
  costs time on every frame.
- rxing adds about 1.1 MiB to an arm64 library with every format (0.5 MiB with QR codes only). The formats are Cargo
  features in three groups, QR codes only by default: [0010](0010-format-features.md).
