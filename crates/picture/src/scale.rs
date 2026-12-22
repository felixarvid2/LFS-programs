//! Making pictures larger and smaller, quickly.

use fast_image_resize::{
    FilterType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
    pixels::PixelType,
};
use image::RgbaImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// For the screen.
    Fast,
    /// For a file.
    Fine,
    /// Each pixel becomes a square, to look at them closely.
    Squares,
}

/// A part of the picture (left, top, width, height) in another size.
pub fn part(image: &RgbaImage, (x, y, w, h): (f64, f64, f64, f64), (to_w, to_h): (u32, u32), how: How) -> RgbaImage {
    let (sw, sh) = image.dimensions();
    let (to_w, to_h) = (to_w.max(1), to_h.max(1));
    if sw == 0 || sh == 0 {
        return RgbaImage::new(to_w, to_h);
    }
    let x = x.clamp(0.0, f64::from(sw) - 1.0);
    let y = y.clamp(0.0, f64::from(sh) - 1.0);
    let w = w.clamp(1.0, f64::from(sw) - x);
    let h = h.clamp(1.0, f64::from(sh) - y);
    if (w, h) == (f64::from(to_w), f64::from(to_h)) && x.fract() == 0.0 && y.fract() == 0.0 {
        return image::imageops::crop_imm(image, x as u32, y as u32, to_w, to_h).to_image();
    }
    let options = ResizeOptions::new().crop(x, y, w, h).resize_alg(match how {
        How::Fast => ResizeAlg::Convolution(FilterType::Bilinear),
        How::Fine => ResizeAlg::Convolution(FilterType::Lanczos3),
        How::Squares => ResizeAlg::Nearest,
    });
    let mut to = Image::new(to_w, to_h, PixelType::U8x4);
    let done = ImageRef::new(sw, sh, image.as_raw(), PixelType::U8x4)
        .ok()
        .and_then(|from| Resizer::new().resize(&from, &mut to, &options).ok());
    match done.and_then(|()| RgbaImage::from_raw(to_w, to_h, to.into_vec())) {
        Some(i) => i,
        None => image::imageops::thumbnail(image, to_w, to_h),
    }
}

/// So that it fits in a box, never larger than it is.
pub fn within(image: &RgbaImage, max: (u32, u32), how: How) -> RgbaImage {
    let (w, h) = image.dimensions();
    let k = (f64::from(max.0) / f64::from(w.max(1))).min(f64::from(max.1) / f64::from(h.max(1)));
    if k >= 1.0 {
        return image.clone();
    }
    let to = ((f64::from(w) * k).round() as u32, (f64::from(h) * k).round() as u32);
    part(image, (0.0, 0.0, f64::from(w), f64::from(h)), to, how)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn sizes() {
        let mut im = RgbaImage::from_pixel(100, 50, Rgba([10, 20, 30, 255]));
        im.put_pixel(60, 30, Rgba([255; 4]));
        assert_eq!(within(&im, (10, 10), How::Fine).dimensions(), (10, 5));
        assert_eq!(within(&im, (500, 500), How::Fine).dimensions(), (100, 50));
        assert_eq!(part(&im, (60.0, 30.0, 1.0, 1.0), (4, 4), How::Squares).get_pixel(3, 3).0, [255; 4]);
        assert_eq!(part(&im, (60.0, 30.0, 2.0, 2.0), (2, 2), How::Fast).get_pixel(0, 0).0, [255; 4]);
        // Outside and nothing at all
        assert_eq!(part(&im, (-50.0, 900.0, 0.0, 9000.0), (0, 7), How::Fast).dimensions(), (1, 7));
        assert_eq!(part(&RgbaImage::new(0, 0), (0.0, 0.0, 1.0, 1.0), (3, 3), How::Fast).dimensions(), (3, 3));
    }
}
