use std::fmt;

/// How far an image must turn clockwise to stand upright: how a camera's
/// sensor is mounted relative to the screen (Android's
/// `SENSOR_ORIENTATION` with the display's rotation, iOS's capture
/// connection). The back camera of a phone held upright is usually
/// [`Rotation::Clockwise90`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Rotation {
    /// Already upright.
    #[default]
    Upright,
    /// A quarter turn clockwise.
    Clockwise90,
    /// A half turn.
    Clockwise180,
    /// Three quarter turns clockwise: a quarter turn counterclockwise.
    Clockwise270,
}

impl Rotation {
    pub(crate) fn upright_size(self, (width, height): (u32, u32)) -> (u32, u32) {
        match self {
            Self::Upright | Self::Clockwise180 => (width, height),
            Self::Clockwise90 | Self::Clockwise270 => (height, width),
        }
    }

    #[cfg(test)]
    pub(crate) fn clockwise(degrees: i32) -> Self {
        match degrees.rem_euclid(360) {
            90 => Self::Clockwise90,
            180 => Self::Clockwise180,
            270 => Self::Clockwise270,
            _ => Self::Upright,
        }
    }

    pub(crate) fn from_kit(rotation: nsh_camera_kit::Rotation) -> Self {
        match rotation {
            nsh_camera_kit::Rotation::Clockwise90 => Self::Clockwise90,
            nsh_camera_kit::Rotation::Clockwise180 => Self::Clockwise180,
            nsh_camera_kit::Rotation::Clockwise270 => Self::Clockwise270,
            _ => Self::Upright,
        }
    }

    pub(crate) fn to_kit(self) -> nsh_camera_kit::Rotation {
        match self {
            Self::Upright => nsh_camera_kit::Rotation::Upright,
            Self::Clockwise90 => nsh_camera_kit::Rotation::Clockwise90,
            Self::Clockwise180 => nsh_camera_kit::Rotation::Clockwise180,
            Self::Clockwise270 => nsh_camera_kit::Rotation::Clockwise270,
        }
    }
}

/// A grayscale image in memory: one byte of luminance per pixel, row after
/// row, each row `row_stride` bytes after the one before. The luminance
/// plane of a camera frame (Android's `YUV_420_888` plane 0, iOS's
/// `420YpCbCr8BiPlanar` plane 0) is one as it is, padding and all.
#[derive(Debug, Clone, Copy)]
pub struct LumaImage<'a> {
    data: &'a [u8],
    width: u32,
    height: u32,
    row_stride: usize,
    rotation: Rotation,
}

impl<'a> LumaImage<'a> {
    /// An image of rows `width` bytes long, one after the other.
    pub fn new(data: &'a [u8], width: u32, height: u32) -> Result<Self, ImageError> {
        Self::with_row_stride(data, width, height, width as usize)
    }

    /// An image whose rows start `row_stride` bytes apart, the bytes after
    /// a row's `width` being padding. The last row may end at its last
    /// pixel, as a camera's plane often does.
    pub fn with_row_stride(
        data: &'a [u8],
        width: u32,
        height: u32,
        row_stride: usize,
    ) -> Result<Self, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::Empty);
        }
        if row_stride < width as usize {
            return Err(ImageError::RowStrideTooSmall { width, row_stride });
        }
        let needed = (height as usize - 1)
            .checked_mul(row_stride)
            .and_then(|rows| rows.checked_add(width as usize))
            .ok_or(ImageError::TooLarge)?;
        if data.len() < needed {
            return Err(ImageError::TooShort {
                needed,
                len: data.len(),
            });
        }
        Ok(Self {
            data,
            width,
            height,
            row_stride,
            rotation: Rotation::Upright,
        })
    }

    /// The same pixels, standing upright once turned by `rotation`.
    pub fn rotated(self, rotation: Rotation) -> Self {
        Self { rotation, ..self }
    }

    /// The width of the pixels as stored, before the rotation.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The height of the pixels as stored, before the rotation.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The turn that stands the image upright.
    pub fn rotation(&self) -> Rotation {
        self.rotation
    }

    /// The width and height of the image once upright.
    pub fn upright_size(&self) -> (u32, u32) {
        self.rotation.upright_size((self.width, self.height))
    }

    pub(crate) fn row(&self, y: usize) -> &'a [u8] {
        let start = y * self.row_stride;
        &self.data[start..start + self.width as usize]
    }

    pub(crate) fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.row_stride + x]
    }
}

/// Why bytes are not a [`LumaImage`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageError {
    /// The width or the height is 0.
    Empty,
    /// Rows start closer together than they are long.
    RowStrideTooSmall {
        /// The row's length.
        width: u32,
        /// The distance between row starts.
        row_stride: usize,
    },
    /// The size does not fit in memory's addresses.
    TooLarge,
    /// There are fewer bytes than the rows need.
    TooShort {
        /// The bytes the rows need.
        needed: usize,
        /// The bytes there are.
        len: usize,
    },
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the image has no pixels"),
            Self::RowStrideTooSmall { width, row_stride } => write!(
                f,
                "rows start {row_stride} bytes apart but are {width} bytes long"
            ),
            Self::TooLarge => f.write_str("the image is too large to address"),
            Self::TooShort { needed, len } => {
                write!(f, "the rows need {needed} bytes but there are {len}")
            }
        }
    }
}

impl std::error::Error for ImageError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degrees_clockwise_are_a_rotation() {
        let cases = [
            (0, Rotation::Upright),
            (90, Rotation::Clockwise90),
            (180, Rotation::Clockwise180),
            (270, Rotation::Clockwise270),
            (360, Rotation::Upright),
            (450, Rotation::Clockwise90),
            (-90, Rotation::Clockwise270),
            (-180, Rotation::Clockwise180),
            (-270, Rotation::Clockwise90),
        ];
        for (degrees, rotation) in cases {
            assert_eq!(Rotation::clockwise(degrees), rotation, "{degrees}°");
        }
    }

    #[test]
    fn angles_between_quarter_turns_are_upright() {
        for degrees in [1, 45, 89, 135, 359, i32::MAX, i32::MIN] {
            assert_eq!(
                Rotation::clockwise(degrees),
                Rotation::Upright,
                "{degrees}°"
            );
        }
    }

    #[test]
    fn a_quarter_turn_swaps_the_upright_size() {
        assert_eq!(Rotation::Upright.upright_size((1280, 720)), (1280, 720));
        assert_eq!(Rotation::Clockwise90.upright_size((1280, 720)), (720, 1280));
        assert_eq!(
            Rotation::Clockwise180.upright_size((1280, 720)),
            (1280, 720)
        );
        assert_eq!(
            Rotation::Clockwise270.upright_size((1280, 720)),
            (720, 1280)
        );
    }
}
