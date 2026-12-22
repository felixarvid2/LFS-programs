//! Writing picture files.

use std::{io::Cursor, path::Path};

use ai_shared::{files, words::tr};
use image::{
    ExtendedColorType, ImageEncoder, ImageFormat, RgbaImage,
    codecs::{jpeg::JpegEncoder, png, webp::WebPEncoder},
};

/// What the camera wrote that is worth keeping. The rest is left out on
/// purpose: a small copy of the picture as it was before is often hidden
/// there, and would show what has been cut away.
const KEPT: [exif::Tag; 17] = {
    use exif::Tag;
    [
        Tag::DateTime, Tag::DateTimeOriginal, Tag::OffsetTimeOriginal, Tag::Make, Tag::Model, Tag::LensModel,
        Tag::ExposureTime, Tag::FNumber, Tag::PhotographicSensitivity, Tag::FocalLength, Tag::Artist, Tag::Copyright,
        Tag::GPSLatitude, Tag::GPSLatitudeRef, Tag::GPSLongitude, Tag::GPSLongitudeRef, Tag::GPSVersionID,
    ]
};

/// How to write it, by the name. None for what can be read but not written.
pub fn format(path: &Path) -> Option<ImageFormat> {
    let f = ImageFormat::from_path(path).ok()?;
    use ImageFormat::{Bmp, Jpeg, Png, Qoi, Tiff, WebP};
    [Png, Jpeg, WebP, Bmp, Tiff, Qoi].contains(&f).then_some(f)
}

fn kept(from: &[u8]) -> Option<Vec<u8>> {
    let read = exif::Reader::new().read_raw(from.to_vec()).ok()?;
    let fields: Vec<_> =
        read.fields().filter(|f| f.ifd_num == exif::In::PRIMARY && KEPT.contains(&f.tag)).collect();
    if fields.is_empty() {
        return None;
    }
    let mut w = exif::experimental::Writer::new();
    fields.iter().for_each(|f| w.push_field(f));
    let mut out = Cursor::new(Vec::new());
    w.write(&mut out, false).ok()?;
    Some(out.into_inner())
}

pub fn png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    encode(image, ImageFormat::Png, None)
}

/// The file's content. `exif` is what the camera wrote, if that is to be kept.
pub fn encode(image: &RgbaImage, format: ImageFormat, exif: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let (w, h) = image.dimensions();
    let exif = exif.and_then(kept);
    let mut out = Vec::new();
    let done = match format {
        ImageFormat::Jpeg => {
            // Nothing can be seen through a JPEG: white is behind.
            let rgb: Vec<u8> = image
                .as_raw()
                .chunks_exact(4)
                .flat_map(|p| {
                    let a = u32::from(p[3]);
                    [p[0], p[1], p[2]].map(|c| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8)
                })
                .collect();
            let mut e = JpegEncoder::new_with_quality(&mut out, 93);
            if let Some(x) = exif {
                let _ = e.set_exif_metadata(x);
            }
            e.write_image(&rgb, w, h, ExtendedColorType::Rgb8)
        }
        ImageFormat::Png => {
            let mut e = png::PngEncoder::new_with_quality(&mut out, png::CompressionType::Default, png::FilterType::Adaptive);
            if let Some(x) = exif {
                let _ = e.set_exif_metadata(x);
            }
            if crate::read::opaque(image) {
                let rgb: Vec<u8> = image.as_raw().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                e.write_image(&rgb, w, h, ExtendedColorType::Rgb8)
            } else {
                e.write_image(image.as_raw(), w, h, ExtendedColorType::Rgba8)
            }
        }
        ImageFormat::WebP => {
            let mut e = WebPEncoder::new_lossless(&mut out);
            if let Some(x) = exif {
                let _ = e.set_exif_metadata(x);
            }
            e.write_image(image.as_raw(), w, h, ExtendedColorType::Rgba8)
        }
        _ => image.write_to(&mut Cursor::new(&mut out), format),
    };
    done.map_err(|e| e.to_string())?;
    Ok(out)
}

/// The whole file is written beside and put in its place at once, so that
/// the old picture is never half gone.
pub fn save(image: &RgbaImage, path: &Path, exif: Option<&[u8]>) -> Result<(), String> {
    let format = format(path).ok_or_else(|| {
        tr("Den sortens bild går inte att spara. Spara som PNG eller JPEG.",
           "This kind of picture cannot be saved. Save it as PNG or JPEG.").to_string()
    })?;
    let data = encode(image, format, exif)?;
    files::write(path, &data, 0o644).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{Field, In, Tag, Value};
    use image::Rgba;

    fn camera() -> Vec<u8> {
        let fields = [
            Field { tag: Tag::Model, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"Pixel 9".to_vec()]) },
            Field { tag: Tag::Orientation, ifd_num: In::PRIMARY, value: Value::Short(vec![6]) },
            Field { tag: Tag::DateTimeOriginal, ifd_num: In::PRIMARY, value: Value::Ascii(vec![b"2026:12:22 14:53:01".to_vec()]) },
        ];
        let mut w = exif::experimental::Writer::new();
        fields.iter().for_each(|f| w.push_field(f));
        let small = b"\xff\xd8HEMLIG\xff\xd9";
        w.set_jpeg(small, In::THUMBNAIL);
        let mut out = Cursor::new(Vec::new());
        w.write(&mut out, false).unwrap();
        out.into_inner()
    }

    #[test]
    fn there_and_back() {
        let d = std::env::temp_dir().join(format!("ai-picture-save-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut im = RgbaImage::from_pixel(30, 20, Rgba([200, 100, 50, 255]));
        im.put_pixel(3, 3, Rgba([1, 2, 3, 0]));
        let from = camera();
        assert!(from.windows(6).any(|w| w == b"HEMLIG"));
        for name in ["a.png", "a.jpg", "a.webp", "a.bmp", "a.tiff"] {
            let p = d.join(name);
            save(&im, &p, Some(&from)).unwrap();
            let got = crate::read::open(&p).unwrap();
            // It was turned already, so that must not be done again.
            assert_eq!(got.size(), (30, 20), "{name}");
            let near = got.image.get_pixel(20, 10).0.iter().zip([200, 100, 50, 255]).all(|(a, b)| a.abs_diff(b) < 6);
            assert!(near, "{name}");
            if ["a.png", "a.jpg", "a.webp"].contains(&name) {
                let about = crate::read::about(&got.exif.unwrap());
                assert!(about.iter().any(|(_, v)| v == "Pixel 9"), "{name} {about:?}");
                assert!(about.iter().any(|(_, v)| v == "2026-12-22 14:53:01"), "{name} {about:?}");
            }
            // The small copy of how it was before is not in the file.
            assert!(!std::fs::read(&p).unwrap().windows(6).any(|w| w == b"HEMLIG"), "{name}");
        }
        assert!(save(&im, &d.join("a.gif"), None).is_err());
        assert!(save(&im, Path::new("/proc/finns-inte/a.png"), None).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
