//! [`Picture`]: a camera frame in color, kept for a paused view to show
//! ([`Picture::to_rgba`]).

use crate::image::LumaImage;

/// A frame's chroma as the camera gives it, beside its luminance: one U
/// (Cb) and one V (Cr) sample for each 2 × 2 pixels, `pixel_stride`
/// bytes apart in rows `row_stride` bytes apart. Android's
/// `YUV_420_888` planes 1 and 2 are one as they are; iOS's biplanar
/// plane 1 is `u`, and the same plane a byte on is `v`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Chroma<'a> {
    u: &'a [u8],
    v: &'a [u8],
    row_stride: usize,
    pixel_stride: usize,
}

impl<'a> Chroma<'a> {
    /// The chroma of a frame `width` × `height` pixels large; `None` when
    /// the planes are too short for it or a stride is too small.
    pub(crate) fn new(
        u: &'a [u8],
        v: &'a [u8],
        row_stride: usize,
        pixel_stride: usize,
        (width, height): (u32, u32),
    ) -> Option<Self> {
        let (columns, rows) = samples(width, height);
        if pixel_stride == 0 || row_stride < (columns - 1) * pixel_stride + 1 {
            return None;
        }
        let needed = (rows - 1)
            .checked_mul(row_stride)?
            .checked_add((columns - 1) * pixel_stride + 1)?;
        (u.len() >= needed && v.len() >= needed).then_some(Self {
            u,
            v,
            row_stride,
            pixel_stride,
        })
    }
}

/// A frame in color, as stored: its luminance, and the U and V samples of
/// each 2 × 2 pixels after it, interleaved; gray without them.
#[derive(Debug, Default)]
pub(crate) struct Picture {
    width: u32,
    height: u32,
    luma: Vec<u8>,
    /// Empty for a frame without chroma.
    chroma: Vec<u8>,
}

impl Picture {
    /// Copies `luma` (as stored, whatever its rotation) and `chroma` in,
    /// keeping the allocations from the frame before.
    pub(crate) fn copy(&mut self, luma: &LumaImage<'_>, chroma: Option<Chroma<'_>>) {
        self.width = luma.width();
        self.height = luma.height();
        self.luma.clear();
        for y in 0..self.height as usize {
            self.luma.extend_from_slice(luma.row(y));
        }
        self.chroma.clear();
        if let Some(chroma) = chroma {
            let (columns, rows) = samples(self.width, self.height);
            for row in 0..rows {
                let start = row * chroma.row_stride;
                for column in 0..columns {
                    let at = start + column * chroma.pixel_stride;
                    self.chroma.extend_from_slice(&[chroma.u[at], chroma.v[at]]);
                }
            }
        }
    }

    /// The width as stored.
    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    /// The height as stored.
    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    /// The luminance, as stored; `rotated` stands it upright.
    pub(crate) fn luma(&self) -> Option<LumaImage<'_>> {
        LumaImage::new(&self.luma, self.width, self.height).ok()
    }

    /// The picture as RGBA, four bytes a pixel, row after row as stored,
    /// into `out`, which keeps its allocation. A camera's YCbCr is
    /// full-range BT.601 (Android's JFIF, iOS's `420f`).
    pub(crate) fn to_rgba(&self, out: &mut Vec<u8>) {
        let (width, height) = (self.width as usize, self.height as usize);
        out.clear();
        out.resize(width * height * 4, u8::MAX);
        if width == 0 {
            return;
        }
        let (columns, _) = samples(self.width, self.height);
        for (y, (row, rgba)) in self
            .luma
            .chunks_exact(width)
            .zip(out.chunks_exact_mut(width * 4))
            .enumerate()
        {
            let chroma = self
                .chroma
                .get(y / 2 * columns * 2..(y / 2 + 1) * columns * 2);
            for (x, (&luma, pixel)) in row.iter().zip(rgba.as_chunks_mut::<4>().0).enumerate() {
                let (u, v) = chroma.map_or((0, 0), |samples| {
                    (
                        i32::from(samples[x / 2 * 2]) - 128,
                        i32::from(samples[x / 2 * 2 + 1]) - 128,
                    )
                });
                let luma = i32::from(luma);
                // 1.402, 0.344136, 0.714136 and 1.772, in 16 fractional bits.
                pixel[0] = clamp(luma + ((91_881 * v) >> 16));
                pixel[1] = clamp(luma - ((22_554 * u + 46_802 * v) >> 16));
                pixel[2] = clamp(luma + ((116_130 * u) >> 16));
            }
        }
    }
}

/// The chroma samples across and down a frame `width` × `height` pixels
/// large: one for each 2 × 2 pixels, an odd last column or row included.
fn samples(width: u32, height: u32) -> (usize, usize) {
    (width.div_ceil(2) as usize, height.div_ceil(2) as usize)
}

fn clamp(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 × 3 pixels, so 2 × 2 samples; each plane in rows of 6 bytes with
    /// a sample every other byte, as Android's semi-planar `YUV_420_888`.
    #[test]
    fn a_frame_reads_its_colors_through_its_strides() {
        let luma = [255, 255, 0, 255, 255, 0, 76, 76, 150];
        let luma = LumaImage::new(&luma, 3, 3).unwrap();
        // Gray, gray; red, green: (U, V) of each sample.
        let samples = [(128, 128), (128, 128), (85, 255), (44, 21)];
        let mut u = vec![0; 6 + 3];
        let mut v = vec![0; 6 + 3];
        for (i, &(cb, cr)) in samples.iter().enumerate() {
            let at = i / 2 * 6 + i % 2 * 2;
            (u[at], v[at]) = (cb, cr);
        }
        let chroma = Chroma::new(&u, &v, 6, 2, (3, 3)).unwrap();
        let mut picture = Picture::default();
        picture.copy(&luma, Some(chroma));
        let mut rgba = Vec::new();
        picture.to_rgba(&mut rgba);
        let pixel = |x: usize, y: usize| &rgba[(y * 3 + x) * 4..][..4];
        assert_eq!(pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(pixel(2, 1), [0, 0, 0, 255]);
        assert_eq!(pixel(0, 2), [254, 1, 0, 255]);
        assert_eq!(pixel(2, 2), [0, 255, 1, 255]);
    }

    #[test]
    fn a_frame_without_chroma_is_gray() {
        let luma = [10, 200];
        let mut picture = Picture::default();
        picture.copy(&LumaImage::new(&luma, 2, 1).unwrap(), None);
        let mut rgba = Vec::new();
        picture.to_rgba(&mut rgba);
        assert_eq!(rgba, [10, 10, 10, 255, 200, 200, 200, 255]);
    }

    #[test]
    fn planes_too_short_for_the_frame_are_no_chroma() {
        let plane = [128; 8];
        // 4 × 4 pixels, 2 × 2 samples 2 bytes apart in rows of 4: 7 bytes.
        assert!(Chroma::new(&plane, &plane, 4, 2, (4, 4)).is_some());
        assert!(Chroma::new(&plane[..6], &plane, 4, 2, (4, 4)).is_none());
        assert!(Chroma::new(&plane, &plane, 2, 2, (4, 4)).is_none());
        assert!(Chroma::new(&plane, &plane, 4, 0, (4, 4)).is_none());
    }
}
