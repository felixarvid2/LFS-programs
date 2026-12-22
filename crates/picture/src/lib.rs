//! Pictures: reading, showing, drawing on, hiding parts of and reading the
//! text in them. The screenshot program and the picture viewer share this.

pub mod editor;
pub mod letters;
pub mod ocr;
pub mod ops;
pub mod read;
pub mod save;
pub mod scale;
pub mod view;

/// From tiny-skia, where the colours are multiplied by how much is seen.
pub fn straight(map: tiny_skia::Pixmap) -> image::RgbaImage {
    let (w, h) = (map.width(), map.height());
    let mut data = map.take();
    for p in data.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    image::RgbaImage::from_raw(w, h, data).unwrap_or_default()
}
