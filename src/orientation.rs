//! How iOS's camera frames stand, and how UIKit draws the picture of one:
//! the arithmetic of `ios.rs`, apart from AVFoundation so that it is
//! tested on every host.

use crate::image::Rotation;

/// Which way the interface stands (UIKit's `UIInterfaceOrientation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Interface {
    Portrait,
    PortraitUpsideDown,
    /// The home button (or the bottom) on the left: the phone's top to the
    /// right.
    LandscapeLeft,
    /// The home button on the right: the phone's top to the left.
    LandscapeRight,
}

impl Interface {
    /// UIKit's raw value; portrait for one UIKit adds later, or
    /// `Unknown`.
    pub(crate) fn from_raw(raw: isize) -> Self {
        match raw {
            2 => Self::PortraitUpsideDown,
            3 => Self::LandscapeRight,
            4 => Self::LandscapeLeft,
            _ => Self::Portrait,
        }
    }

    /// AVFoundation's `AVCaptureVideoOrientation` for it, whose values
    /// are UIKit's: a preview stands upright in it.
    pub(crate) fn video_orientation(self) -> isize {
        match self {
            Self::Portrait => 1,
            Self::PortraitUpsideDown => 2,
            Self::LandscapeRight => 3,
            Self::LandscapeLeft => 4,
        }
    }
}

/// The turn that stands a frame upright in `interface`, the frames coming
/// upright for the phone held upright and unmirrored. A phone turned a
/// quarter counterclockwise (`LandscapeRight`) turns the back camera's
/// picture a quarter clockwise, so it turns back counterclockwise; the
/// front camera looks the other way, so its picture turns the other way.
pub(crate) fn rotation(interface: Interface, front: bool) -> Rotation {
    match (interface, front) {
        (Interface::Portrait, _) => Rotation::Upright,
        (Interface::PortraitUpsideDown, _) => Rotation::Clockwise180,
        (Interface::LandscapeRight, false) | (Interface::LandscapeLeft, true) => {
            Rotation::Clockwise270
        }
        (Interface::LandscapeLeft, false) | (Interface::LandscapeRight, true) => {
            Rotation::Clockwise90
        }
    }
}

/// UIKit's `UIImageOrientation` (raw) that draws a picture stored as the
/// frames are the way the view shows frames: turned by `rotation`, then
/// left for right if `mirrored`.
pub(crate) fn image_orientation(rotation: Rotation, mirrored: bool) -> isize {
    const UP: isize = 0;
    const DOWN: isize = 1;
    const LEFT: isize = 2;
    const RIGHT: isize = 3;
    const UP_MIRRORED: isize = 4;
    const DOWN_MIRRORED: isize = 5;
    const LEFT_MIRRORED: isize = 6;
    const RIGHT_MIRRORED: isize = 7;
    match (rotation, mirrored) {
        (Rotation::Upright, false) => UP,
        (Rotation::Clockwise90, false) => RIGHT,
        (Rotation::Clockwise180, false) => DOWN,
        (Rotation::Clockwise270, false) => LEFT,
        (Rotation::Upright, true) => UP_MIRRORED,
        // A quarter clockwise, then mirrored: the picture transposed.
        (Rotation::Clockwise90, true) => LEFT_MIRRORED,
        (Rotation::Clockwise180, true) => DOWN_MIRRORED,
        (Rotation::Clockwise270, true) => RIGHT_MIRRORED,
    }
}

/// The zoom used for `wanted`: from 1 to `most`, 1 for what is not a
/// number.
pub(crate) fn zoom_of(wanted: f64, most: f64) -> f64 {
    if wanted.is_nan() {
        return 1.0;
    }
    wanted.clamp(1.0, most.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Point, turned};

    /// Where UIKit draws pixel (`x`, `y`) of a picture `w` × `h` stored
    /// in `orientation`, by the EXIF orientation each one is (Apple's
    /// `UIImageOrientation` documentation): written apart from
    /// `image_orientation`, to check it.
    fn drawn(orientation: isize, (x, y): (f32, f32), (w, h): (f32, f32)) -> (f32, f32) {
        match orientation {
            0 => (x, y),         // EXIF 1
            4 => (w - x, y),     // EXIF 2, flipped left for right
            1 => (w - x, h - y), // EXIF 3, a half turn
            5 => (x, h - y),     // EXIF 4, flipped top for bottom
            6 => (y, x),         // EXIF 5, transposed
            3 => (h - y, x),     // EXIF 6, a quarter clockwise
            7 => (h - y, w - x), // EXIF 7, transversed
            2 => (y, w - x),     // EXIF 8, a quarter counterclockwise
            _ => unreachable!("not a UIImageOrientation: {orientation}"),
        }
    }

    #[test]
    fn the_held_picture_is_drawn_as_the_pipeline_places_its_codes() {
        let size = (1280_u32, 720_u32);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let points = [(0.0, 0.0), (100.0, 40.0), (w, 10.0), (3.0, h)];
        for rotation in [
            Rotation::Upright,
            Rotation::Clockwise90,
            Rotation::Clockwise180,
            Rotation::Clockwise270,
        ] {
            let upright = rotation.upright_size(size).0 as f32;
            for mirrored in [false, true] {
                let orientation = image_orientation(rotation, mirrored);
                for (x, y) in points {
                    let placed = turned(Point::new(x, y), size, Rotation::Upright, rotation);
                    let placed = if mirrored {
                        (upright - placed.x, placed.y)
                    } else {
                        (placed.x, placed.y)
                    };
                    assert_eq!(
                        drawn(orientation, (x, y), (w, h)),
                        placed,
                        "{rotation:?}, mirrored {mirrored}, ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn a_half_turn_turns_both_cameras_alike() {
        for front in [false, true] {
            assert_eq!(rotation(Interface::Portrait, front), Rotation::Upright);
            assert_eq!(
                rotation(Interface::PortraitUpsideDown, front),
                Rotation::Clockwise180
            );
        }
    }

    #[test]
    fn a_quarter_turn_turns_the_cameras_opposite_ways() {
        for interface in [Interface::LandscapeLeft, Interface::LandscapeRight] {
            let back = rotation(interface, false);
            let front = rotation(interface, true);
            assert_ne!(back, front, "{interface:?}");
            assert!(
                matches!(back, Rotation::Clockwise90 | Rotation::Clockwise270),
                "{interface:?}"
            );
        }
        assert_eq!(
            rotation(Interface::LandscapeRight, false),
            Rotation::Clockwise270
        );
    }

    #[test]
    fn uikit_orientations_read_as_avfoundation_takes_them() {
        for raw in 1..=4 {
            assert_eq!(Interface::from_raw(raw).video_orientation(), raw);
        }
        assert_eq!(Interface::from_raw(0), Interface::Portrait);
        assert_eq!(Interface::from_raw(9), Interface::Portrait);
    }

    #[test]
    fn the_zoom_stays_within_the_camera() {
        assert_eq!(zoom_of(2.0, 10.0), 2.0);
        assert_eq!(zoom_of(0.5, 10.0), 1.0);
        assert_eq!(zoom_of(40.0, 10.0), 10.0);
        assert_eq!(zoom_of(f64::NAN, 10.0), 1.0);
        assert_eq!(zoom_of(3.0, 0.0), 1.0);
    }
}
