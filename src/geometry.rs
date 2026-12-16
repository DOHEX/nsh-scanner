//! Where codes are: [`Point`] and [`Rect`] in an upright image's pixels
//! (or a view's points), the [`Region`] a decode reads, the window of
//! pixels it copies, and how a camera's frame fills its view.

use nsh_core::prelude::*;

use crate::image::{LumaImage, Rotation};

/// A point, `x` to the right and `y` down from the top-left corner: of an
/// upright image's pixels, or of a view's points.
#[derive(Debug, Clone, Copy, PartialEq, Default, JsObject)]
#[non_exhaustive]
pub struct Point {
    /// From the left edge.
    pub x: f32,
    /// From the top edge.
    pub y: f32,
}

impl Point {
    /// The point (`x`, `y`).
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// An axis-aligned rectangle: of an upright image's pixels, or of a view's
/// points.
#[derive(Debug, Clone, Copy, PartialEq, Default, JsObject)]
#[non_exhaustive]
pub struct Rect {
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The width.
    pub width: f32,
    /// The height.
    pub height: f32,
}

impl Rect {
    /// The rectangle from (`x`, `y`), `width` wide and `height` high.
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The smallest rectangle holding `points`; empty at the origin for
    /// none.
    pub(crate) fn around(points: &[Point]) -> Self {
        let Some(first) = points.first() else {
            return Self::default();
        };
        let (mut min, mut max) = (*first, *first);
        for p in &points[1..] {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
        }
        Self::new(min.x, min.y, max.x - min.x, max.y - min.y)
    }
}

/// Part of an upright image or of a view, in fractions of its width and
/// height: `x` and `width` of the width, `y` and `height` of the height.
/// The default is the whole. The part outside is left out, and a region
/// with nothing inside finds nothing.
#[derive(Debug, Clone, Copy, PartialEq, JsObject)]
#[non_exhaustive]
pub struct Region {
    /// The left edge, from 0 (the left) to 1 (the right).
    pub x: f32,
    /// The top edge, from 0 (the top) to 1 (the bottom).
    pub y: f32,
    /// The width, a fraction of the whole's.
    pub width: f32,
    /// The height, a fraction of the whole's.
    pub height: f32,
}

impl Region {
    /// The whole image.
    pub const WHOLE: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    /// The region from (`x`, `y`), `width` wide and `height` high, in
    /// fractions of the image.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl Default for Region {
    fn default() -> Self {
        Self::WHOLE
    }
}

/// The whole pixels of an upright image a decode reads: its region,
/// widened to whole pixels and cut to the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Window {
    /// The pixels of `region` in `image` once upright; `None` when it has
    /// none (a region outside the image, empty or not a number).
    pub(crate) fn of(image: &LumaImage<'_>, region: Region) -> Option<Self> {
        let (width, height) = image.upright_size();
        let (left, right) = span(region.x, region.width, width);
        let (top, bottom) = span(region.y, region.height, height);
        // Lazily: an empty span may end before it starts (a negative size).
        (right > left && bottom > top).then(|| Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        })
    }

    /// Copies the window's pixels, upright, into `out`: `height` rows of
    /// `width` bytes. `out` keeps its allocation from one frame to the
    /// next.
    pub(crate) fn copy(&self, image: &LumaImage<'_>, out: &mut Vec<u8>) {
        let (left, top) = (self.left as usize, self.top as usize);
        let (width, height) = (self.width as usize, self.height as usize);
        let (stored_width, stored_height) = (image.width() as usize, image.height() as usize);
        out.clear();
        out.reserve(width * height);
        // Upright pixel (u, v) is stored at the pixel each arm names.
        match image.rotation() {
            // (u, v)
            Rotation::Upright => {
                for v in top..top + height {
                    out.extend_from_slice(&image.row(v)[left..left + width]);
                }
            }
            // (stored_width - 1 - u, stored_height - 1 - v)
            Rotation::Clockwise180 => {
                for v in top..top + height {
                    let row = image.row(stored_height - 1 - v);
                    let start = stored_width - left - width;
                    out.extend(row[start..start + width].iter().rev());
                }
            }
            // (v, stored_height - 1 - u)
            Rotation::Clockwise90 => {
                for v in top..top + height {
                    out.extend((left..left + width).map(|u| image.at(v, stored_height - 1 - u)));
                }
            }
            // (stored_width - 1 - v, u)
            Rotation::Clockwise270 => {
                for v in top..top + height {
                    out.extend((left..left + width).map(|u| image.at(stored_width - 1 - v, u)));
                }
            }
        }
    }

    /// Point (`x`, `y`) of the window's pixels as a point of the whole
    /// upright image.
    pub(crate) fn to_image(self, x: f32, y: f32) -> Point {
        Point::new(x + self.left as f32, y + self.top as f32)
    }
}

/// How an upright frame fills the view showing it, as a camera's preview
/// does: scaled to cover the view, centered, its overflow cut off; and
/// mirrored, left for right, as a front camera's preview shows it.
#[cfg(any(target_os = "android", target_os = "ios", test))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fill {
    /// The frame's width and height, in pixels.
    frame: (f32, f32),
    /// The view's width and height, in points.
    view: (f32, f32),
    /// Points per pixel.
    scale: f32,
    /// Where the frame's top-left corner is in the view (negative on the
    /// sides cut off).
    offset: (f32, f32),
    /// Whether the view shows the frame left for right.
    mirrored: bool,
}

#[cfg(any(target_os = "android", target_os = "ios", test))]
impl Fill {
    /// A `frame` (upright pixels) covering a `view` (points); `None`
    /// while either is empty (a view not laid out yet).
    pub(crate) fn new(frame: (u32, u32), view: (f32, f32)) -> Option<Self> {
        let frame = (frame.0 as f32, frame.1 as f32);
        // `!(… > 0)` also refuses what is not a number.
        if !(frame.0 > 0.0 && frame.1 > 0.0 && view.0 > 0.0 && view.1 > 0.0) {
            return None;
        }
        let scale = (view.0 / frame.0).max(view.1 / frame.1);
        Some(Self {
            frame,
            view,
            scale,
            offset: (
                (view.0 - frame.0 * scale) / 2.0,
                (view.1 - frame.1 * scale) / 2.0,
            ),
            mirrored: false,
        })
    }

    /// The same fill, the view showing the frame left for right
    /// (`mirrored`, a front camera's) or as it is.
    pub(crate) fn mirrored(self, mirrored: bool) -> Self {
        Self { mirrored, ..self }
    }

    /// Whether the view shows the frame left for right.
    pub(crate) fn is_mirrored(&self) -> bool {
        self.mirrored
    }

    /// `area` of the view (fractions of the view) as a region of the
    /// frame (fractions of the frame).
    pub(crate) fn region(&self, area: Region) -> Region {
        // Centered, so a mirrored view mirrors the frame about its middle:
        // the area's mirror image in the view is its place in the frame.
        let x = if self.mirrored {
            1.0 - area.x - area.width
        } else {
            area.x
        };
        let to_frame =
            |at: f32, view: f32, offset: f32, frame: f32| (at * view - offset) / self.scale / frame;
        Region::new(
            to_frame(x, self.view.0, self.offset.0, self.frame.0),
            to_frame(area.y, self.view.1, self.offset.1, self.frame.1),
            area.width * self.view.0 / self.scale / self.frame.0,
            area.height * self.view.1 / self.scale / self.frame.1,
        )
    }

    /// A point of the frame's pixels as a point of the view.
    pub(crate) fn to_view(self, point: Point) -> Point {
        let x = if self.mirrored {
            self.frame.0 - point.x
        } else {
            point.x
        };
        Point::new(
            x * self.scale + self.offset.0,
            point.y * self.scale + self.offset.1,
        )
    }

    /// The view's width and height, in points.
    pub(crate) fn view(&self) -> (f32, f32) {
        self.view
    }
}

/// `point` of an image stored `size` pixels large, standing upright once
/// turned by `from`, as a point of the image standing upright once turned
/// by `to`.
#[cfg(any(target_os = "android", target_os = "ios", test))]
pub(crate) fn turned(point: Point, size: (u32, u32), from: Rotation, to: Rotation) -> Point {
    let (width, height) = (size.0 as f32, size.1 as f32);
    // As stored.
    let (x, y) = match from {
        Rotation::Upright => (point.x, point.y),
        Rotation::Clockwise90 => (point.y, height - point.x),
        Rotation::Clockwise180 => (width - point.x, height - point.y),
        Rotation::Clockwise270 => (width - point.y, point.x),
    };
    match to {
        Rotation::Upright => Point::new(x, y),
        Rotation::Clockwise90 => Point::new(height - y, x),
        Rotation::Clockwise180 => Point::new(width - x, height - y),
        Rotation::Clockwise270 => Point::new(y, width - x),
    }
}

/// The whole pixels from `start` to `start + len` (fractions of `size`),
/// cut to `0..size`.
fn span(start: f32, len: f32, size: u32) -> (u32, u32) {
    let size = size as f32;
    // A float that is not a number turns into 0 as an integer.
    let from = (start * size).floor().clamp(0.0, size) as u32;
    let to = ((start + len) * size).ceil().clamp(0.0, size) as u32;
    (from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stored 3 wide and 2 high:
    ///
    /// ```text
    /// 0 1 2
    /// 3 4 5
    /// ```
    const STORED: [u8; 6] = [0, 1, 2, 3, 4, 5];

    fn upright(rotation: Rotation, region: Region) -> (Option<Window>, Vec<u8>) {
        let image = LumaImage::new(&STORED, 3, 2).unwrap().rotated(rotation);
        let window = Window::of(&image, region);
        let mut out = vec![9; 1];
        if let Some(window) = window {
            window.copy(&image, &mut out);
        }
        (window, out)
    }

    #[test]
    fn each_rotation_stands_the_image_upright() {
        let whole = Region::WHOLE;
        assert_eq!(upright(Rotation::Upright, whole).1, [0, 1, 2, 3, 4, 5]);
        // Turned a quarter clockwise: the left column, bottom up, is the top row.
        assert_eq!(upright(Rotation::Clockwise90, whole).1, [3, 0, 4, 1, 5, 2]);
        assert_eq!(upright(Rotation::Clockwise180, whole).1, [5, 4, 3, 2, 1, 0]);
        assert_eq!(upright(Rotation::Clockwise270, whole).1, [2, 5, 1, 4, 0, 3]);
    }

    /// The middle of each pixel of the image standing one way, turned to
    /// another, is the middle of the same pixel as it stands that way.
    #[test]
    fn a_point_turns_with_the_image_it_is_in() {
        let ways = [
            Rotation::Upright,
            Rotation::Clockwise90,
            Rotation::Clockwise180,
            Rotation::Clockwise270,
        ];
        for from in ways {
            let before = upright(from, Region::WHOLE).1;
            let from_width = from.upright_size((3, 2)).0 as usize;
            for to in ways {
                let after = upright(to, Region::WHOLE).1;
                let to_width = to.upright_size((3, 2)).0 as usize;
                for (i, pixel) in before.iter().enumerate() {
                    let middle =
                        Point::new((i % from_width) as f32 + 0.5, (i / from_width) as f32 + 0.5);
                    let at = turned(middle, (3, 2), from, to);
                    let index = at.y.floor() as usize * to_width + at.x.floor() as usize;
                    assert_eq!(after[index], *pixel, "{from:?} to {to:?}, pixel {i}");
                }
            }
        }
    }

    #[test]
    fn a_region_reads_its_pixels_of_the_upright_image() {
        // Upright after a quarter turn (2 wide, 3 high):
        //
        // 3 0
        // 4 1
        // 5 2
        let (window, out) = upright(
            Rotation::Clockwise90,
            Region::new(0.5, 1.0 / 3.0, 0.5, 2.0 / 3.0),
        );
        let window = window.unwrap();
        assert_eq!(
            (window.left, window.top, window.width, window.height),
            (1, 1, 1, 2)
        );
        assert_eq!(out, [1, 2]);
        assert_eq!(window.to_image(0.5, 1.5), Point::new(1.5, 2.5));
    }

    #[test]
    fn a_region_widens_to_whole_pixels_and_stops_at_the_edges() {
        let (window, out) = upright(Rotation::Upright, Region::new(0.4, -1.0, 5.0, 1.4));
        let window = window.unwrap();
        assert_eq!(
            (window.left, window.top, window.width, window.height),
            (1, 0, 2, 1)
        );
        assert_eq!(out, [1, 2]);
    }

    #[test]
    fn a_region_without_pixels_reads_nothing() {
        for region in [
            Region::new(0.0, 0.0, 0.0, 1.0),
            Region::new(1.0, 0.0, 0.5, 1.0),
            Region::new(f32::NAN, 0.0, 1.0, 1.0),
            // Ending before it starts.
            Region::new(0.5, 0.5, -0.4, -0.4),
        ] {
            assert_eq!(upright(Rotation::Upright, region).0, None, "{region:?}");
        }
    }

    #[test]
    fn a_frame_covers_its_view_and_cuts_its_overflow_evenly() {
        // A 720 × 1280 frame in a view as tall but relatively wider: the
        // frame's width fills the view's, and its height overflows.
        let fill = Fill::new((720, 1280), (400.0, 600.0)).unwrap();
        let scale = 400.0 / 720.0;
        let cut = (1280.0 * scale - 600.0) / 2.0;
        let origin = fill.to_view(Point::new(0.0, 0.0));
        assert!(
            origin.x.abs() < 1e-3 && (origin.y + cut).abs() < 1e-3,
            "{origin:?}"
        );
        let corner = fill.to_view(Point::new(720.0, 1280.0));
        assert!((corner.x - 400.0).abs() < 1e-3 && (corner.y - (600.0 + cut)).abs() < 1e-3);

        // The whole view is the frame's whole width and its middle rows.
        let whole = fill.region(Region::WHOLE);
        let rows = 600.0 / scale / 1280.0;
        assert!(
            whole.x.abs() < 1e-6 && (whole.width - 1.0).abs() < 1e-6,
            "{whole:?}"
        );
        assert!((whole.y - (1.0 - rows) / 2.0).abs() < 1e-6, "{whole:?}");
        assert!((whole.height - rows).abs() < 1e-6, "{whole:?}");

        // A point of the region maps back to the view where it was asked.
        let area = Region::new(0.25, 0.5, 0.5, 0.25);
        let region = fill.region(area);
        let back = fill.to_view(Point::new(region.x * 720.0, region.y * 1280.0));
        assert!(
            (back.x - 100.0).abs() < 1e-3 && (back.y - 300.0).abs() < 1e-3,
            "{back:?}"
        );
    }

    #[test]
    fn a_mirrored_view_shows_the_frame_left_for_right() {
        // A front camera's frame, 720 × 1280, cut at the top and bottom of
        // a view 400 × 600, its preview a mirror image.
        let plain = Fill::new((720, 1280), (400.0, 600.0)).unwrap();
        let fill = plain.mirrored(true);
        assert!(fill.is_mirrored() && !plain.is_mirrored());
        // The frame's left edge is the view's right, rows unchanged.
        let left = fill.to_view(Point::new(0.0, 640.0));
        assert!(
            (left.x - 400.0).abs() < 1e-3 && (left.y - 300.0).abs() < 1e-3,
            "{left:?}"
        );
        let point = Point::new(180.0, 200.0);
        let (shown, as_is) = (fill.to_view(point), plain.to_view(point));
        assert!(
            (shown.x - (400.0 - as_is.x)).abs() < 1e-3,
            "{shown:?} {as_is:?}"
        );
        assert!((shown.y - as_is.y).abs() < 1e-3);

        // The view's left quarter is the frame's right quarter, and its
        // points map back where they were asked.
        let area = Region::new(0.0, 0.25, 0.25, 0.5);
        let region = fill.region(area);
        assert!(
            (region.x - 0.75).abs() < 1e-6 && (region.width - 0.25).abs() < 1e-6,
            "{region:?}"
        );
        assert_eq!(region.y, plain.region(area).y);
        let corner = fill.to_view(Point::new(
            (region.x + region.width) * 720.0,
            region.y * 1280.0,
        ));
        assert!(
            (corner.x - 0.0).abs() < 1e-3 && (corner.y - 150.0).abs() < 1e-3,
            "{corner:?}"
        );
    }

    #[test]
    fn nothing_fills_an_empty_view() {
        assert_eq!(Fill::new((720, 1280), (0.0, 600.0)), None);
        assert_eq!(Fill::new((720, 1280), (f32::NAN, 600.0)), None);
        assert_eq!(Fill::new((0, 1280), (400.0, 600.0)), None);
    }

    #[test]
    fn padding_after_each_row_is_not_read() {
        // Rows 3 bytes long, 5 apart; the last row ends at its last pixel.
        let stored = [0, 1, 2, 77, 77, 3, 4, 5];
        let image = LumaImage::with_row_stride(&stored, 3, 2, 5)
            .unwrap()
            .rotated(Rotation::Clockwise270);
        let mut out = Vec::new();
        Window::of(&image, Region::WHOLE)
            .unwrap()
            .copy(&image, &mut out);
        assert_eq!(out, [2, 5, 1, 4, 0, 3]);
    }
}
