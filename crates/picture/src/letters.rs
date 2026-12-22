//! Writing on a picture, with the system's own letters.

use cosmic::iced::{
    advanced::graphics::text::{cosmic_text, font_system},
    font::{Family, Weight},
};
use cosmic_text::{Attrs, Buffer, Metrics, Shaping, SwashCache};
use image::RgbaImage;

use crate::ops::{At, Rgb, letters};

/// One line is this many times higher than its letters.
pub const LINE: f32 = 1.3;

pub fn write(image: &mut RgbaImage, at: At, text: &str, color: Rgb, width: f32) {
    let size = letters(width);
    let Ok(mut fonts) = font_system().write() else { return };
    let fonts = fonts.raw();
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size * LINE));
    buffer.set_size(None, None);
    let font = cosmic::font::semibold();
    let family = match font.family {
        Family::Name(n) => cosmic_text::Family::Name(n),
        _ => cosmic_text::Family::SansSerif,
    };
    debug_assert_eq!(font.weight, Weight::Semibold);
    let attrs = Attrs::new().family(family).weight(cosmic_text::Weight::SEMIBOLD);
    buffer.set_text(text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    let ink = cosmic_text::Color::rgb(color[0], color[1], color[2]);
    let (left, top) = (at.x.round() as i32, at.y.round() as i32);
    buffer.draw(fonts, &mut SwashCache::new(), ink, |x, y, w, h, c| {
        for (px, py) in (0..h as i32).flat_map(|dy| (0..w as i32).map(move |dx| (left + x + dx, top + y + dy))) {
            if let (Ok(px), Ok(py)) = (u32::try_from(px), u32::try_from(py)) {
                crate::ops::cover(image, (px, py), (1, 1), [c.r(), c.g(), c.b()], false, |_, _| c.a());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_seen() {
        let mut im = RgbaImage::from_pixel(200, 60, image::Rgba([255; 4]));
        write(&mut im, At::new(10.0, 10.0), "Hej åäö", [255, 0, 0], 5.0);
        let red = |im: &RgbaImage| im.pixels().filter(|p| p.0[0] == 255 && p.0[1] < 100).count();
        assert!(red(&im) > 100, "{}", red(&im));
        // Over the edge, and nothing
        write(&mut im, At::new(-20.0, 50.0), "Hej 🦀\nrad", [0, 0, 0], 9.0);
        write(&mut im, At::new(5.0, 5.0), "", [0, 0, 0], 9.0);
    }
}
