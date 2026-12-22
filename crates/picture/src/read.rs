//! Reading picture files: every kind becomes the same thing, upright and
//! in the screen's colours.

use std::{
    fs::File,
    io::{BufReader, Cursor, Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
    time::Duration,
};

use ai_shared::words::tr;
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    metadata::Orientation,
};
use jxl_oxide::integration::JxlDecoder;

/// What the files are called that can be opened.
pub const ENDINGS: [&str; 24] = [
    "png", "apng", "jpg", "jpeg", "jpe", "jfif", "gif", "webp", "avif", "jxl", "bmp", "dib", "tif", "tiff", "ico",
    "pnm", "ppm", "pgm", "pbm", "pam", "qoi", "tga", "svg", "svgz",
];

/// A drawing has no size of its own in pixels: the longest side becomes this.
const DRAWING: f32 = 2400.0;
/// An animation may take this much memory. What does not fit is left out.
const FRAMES: usize = 512 << 20;

/// One picture of an animation, and how long it is shown.
pub type Frame = (Arc<RgbaImage>, Duration);

#[derive(Debug, Clone)]
pub struct Picture {
    pub image: Arc<RgbaImage>,
    /// Empty unless it moves.
    pub frames: Vec<Frame>,
    /// "JPEG", "PNG" and so on.
    pub kind: &'static str,
    /// What the camera wrote, as it is in the file.
    pub exif: Option<Arc<Vec<u8>>>,
    /// Nothing can be seen through it.
    pub opaque: bool,
}

impl Picture {
    pub fn new(image: RgbaImage, kind: &'static str) -> Self {
        let opaque = opaque(&image);
        Self { image: Arc::new(image), frames: Vec::new(), kind, exif: None, opaque }
    }

    pub fn size(&self) -> (u32, u32) {
        self.image.dimensions()
    }
}

pub fn opaque(image: &RgbaImage) -> bool {
    image.as_raw().chunks_exact(4).all(|p| p[3] == 255)
}

/// Can it be opened, by its name?
pub fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ENDINGS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

fn plain(e: impl std::fmt::Display) -> String {
    format!("{} {e}", tr("Bilden är trasig eller av okänt slag:", "The picture is broken or of an unknown kind:"))
}

pub fn open(path: &Path) -> Result<Picture, String> {
    let mut file = File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => tr("Filen finns inte längre", "The file is no longer there").to_string(),
        std::io::ErrorKind::PermissionDenied => {
            tr("Du har inte rätt att läsa filen", "You may not read this file").to_string()
        }
        _ => e.to_string(),
    })?;
    let mut head = Vec::new();
    (&mut file).take(64).read_to_end(&mut head).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    if head.is_empty() {
        return Err(tr("Filen är tom", "The file is empty").into());
    }
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    if head.get(4..8) == Some(b"ftyp")
        && [&b"heic"[..], b"heix", b"hevc", b"heim", b"heis", b"mif1", b"msf1"].contains(&&head[8..12.min(head.len())])
        && ending != "avif"
    {
        // The patents on HEVC are why nothing free that is small reads it.
        return Err(tr(
            "HEIC-bilder går inte att öppna här. På en iPhone kan du välja JPEG under \
             Inställningar › Kamera › Format › Mest kompatibelt.",
            "HEIC pictures cannot be opened here. On an iPhone, choose JPEG in \
             Settings › Camera › Formats › Most Compatible.",
        )
        .into());
    }
    let format = image::guess_format(&head).ok();
    if format.is_none() && matches!(ending.as_str(), "svg" | "svgz") {
        let mut data = Vec::new();
        file.read_to_end(&mut data).map_err(|e| e.to_string())?;
        return drawing(&data, path.parent());
    }
    let jxl = head.starts_with(&[0xff, 0x0a]) || head.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n");
    if jxl {
        return still(JxlDecoder::new(BufReader::new(file)).map_err(plain)?, "JPEG XL");
    }
    // Targa has nothing at the beginning that tells what it is.
    let format = format.or((ending == "tga").then_some(ImageFormat::Tga)).ok_or_else(|| {
        tr("Det här är ingen bild som går att öppna", "This is not a picture that can be opened").to_string()
    })?;
    if let Some(p) = moving(format, &mut file)? {
        return Ok(p);
    }
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut reader = ImageReader::with_format(BufReader::new(file), format);
    let mut limits = image::Limits::default();
    // 48 megapixels with 16 bits a colour, and something over.
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    still(reader.into_decoder().map_err(plain)?, name(format))
}

/// From memory, for what is on the clipboard.
pub fn from_bytes(data: &[u8]) -> Result<Picture, String> {
    let format = image::guess_format(data).map_err(plain)?;
    still(ImageReader::with_format(Cursor::new(data), format).into_decoder().map_err(plain)?, name(format))
}

fn name(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Gif => "GIF",
        ImageFormat::WebP => "WebP",
        ImageFormat::Avif => "AVIF",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::Ico => "ICO",
        ImageFormat::Pnm => "PNM",
        ImageFormat::Qoi => "QOI",
        ImageFormat::Tga => "TGA",
        _ => "",
    }
}

fn still(mut decoder: impl ImageDecoder, kind: &'static str) -> Result<Picture, String> {
    let icc = decoder.icc_profile().ok().flatten();
    let exif = decoder.exif_metadata().ok().flatten();
    // Asked for before the pixels, which use the decoder up.
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(plain)?;
    // JPEG XL turns the picture by itself.
    if kind != "JPEG XL" {
        image.apply_orientation(turn);
    }
    let mut image = image.into_rgba8();
    if let Some(icc) = icc {
        to_screen(&mut image, &icc);
    }
    Ok(Picture { exif: exif.map(Arc::new), ..Picture::new(image, kind) })
}

/// Pictures from phones are often in Display P3, which looks dull when it is
/// shown as if it were sRGB.
fn to_screen(image: &mut RgbaImage, icc: &[u8]) {
    use moxcms::{ColorProfile, Layout, TransformOptions};
    let Ok(from) = ColorProfile::new_from_slice(icc) else { return };
    // Grey and CMYK have been made into RGB already.
    if from.color_space != moxcms::DataColorSpace::Rgb {
        return;
    }
    let to = ColorProfile::new_srgb();
    let Ok(change) = from.create_transform_8bit(Layout::Rgba, &to, Layout::Rgba, TransformOptions::default()) else {
        return;
    };
    let before = std::mem::take(image);
    let (w, h) = before.dimensions();
    let mut after = vec![0; before.as_raw().len()];
    // In as many parts as there are cores: a big photo takes a while.
    let cores = std::thread::available_parallelism().map_or(4, usize::from);
    let part = (h as usize).div_ceil(cores).max(1) * w as usize * 4;
    let fine = std::thread::scope(|s| {
        let work: Vec<_> = before
            .as_raw()
            .chunks(part)
            .zip(after.chunks_mut(part))
            .map(|(a, b)| s.spawn(|| change.transform(a, b).is_ok()))
            .collect();
        work.into_iter().all(|w| w.join().unwrap_or(false))
    });
    *image = if fine { RgbaImage::from_raw(w, h, after).unwrap_or(before) } else { before };
}

/// The pictures of an animation. None if it stands still.
fn moving(format: ImageFormat, file: &mut File) -> Result<Option<Picture>, String> {
    let read = BufReader::new(&mut *file);
    let frames = match format {
        ImageFormat::Gif => GifDecoder::new(read).map_err(plain)?.into_frames(),
        ImageFormat::WebP => {
            let d = WebPDecoder::new(read).map_err(plain)?;
            if !d.has_animation() {
                return Ok(None);
            }
            d.into_frames()
        }
        ImageFormat::Png => {
            let d = PngDecoder::new(read).map_err(plain)?;
            if !d.is_apng().unwrap_or(false) {
                return Ok(None);
            }
            d.apng().map_err(plain)?.into_frames()
        }
        _ => return Ok(None),
    };
    let mut all: Vec<Frame> = Vec::new();
    let mut taken = 0;
    for f in frames {
        let f = match f {
            Ok(f) => f,
            // The end is missing: show what there is.
            Err(_) if !all.is_empty() => break,
            Err(e) => return Err(plain(e)),
        };
        let (n, d) = f.delay().numer_denom_ms();
        let wait = Duration::from_millis(u64::from(n / d.max(1)));
        // Browsers read "as fast as possible" as ten a second, so files count on it.
        let wait = if wait < Duration::from_millis(20) { Duration::from_millis(100) } else { wait };
        let image = f.into_buffer();
        taken += image.as_raw().len();
        all.push((Arc::new(image), wait));
        if taken > FRAMES {
            break;
        }
    }
    let Some((first, _)) = all.first().cloned() else { return Ok(None) };
    if all.len() == 1 {
        all.clear();
    }
    let seen = opaque(&first) && all.iter().all(|(f, _)| opaque(f));
    Ok(Some(Picture { image: first, frames: all, kind: name(format), exif: None, opaque: seen }))
}

/// SVG, large enough to look at closely.
fn drawing(data: &[u8], folder: Option<&Path>) -> Result<Picture, String> {
    use resvg::{tiny_skia, usvg};
    let mut options = usvg::Options { resources_dir: folder.map(Path::to_path_buf), ..Default::default() };
    options.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_data(data, &options).map_err(plain)?;
    let size = tree.size();
    let k = DRAWING / size.width().max(size.height());
    let (w, h) = ((size.width() * k).round().max(1.0), (size.height() * k).round().max(1.0));
    let mut map = tiny_skia::Pixmap::new(w as u32, h as u32)
        .ok_or_else(|| tr("Bilden är för stor", "The picture is too large").to_string())?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut map.as_mut());
    Ok(Picture::new(crate::straight(map), "SVG"))
}

/// What the camera wrote, for showing: "Kamera" – "Google Pixel 9".
pub fn about(exif: &[u8]) -> Vec<(&'static str, String)> {
    use exif::{In, Tag};
    let Ok(read) = exif::Reader::new().read_raw(exif.to_vec()) else { return Vec::new() };
    let shown = |t: Tag| {
        read.get_field(t, In::PRIMARY)
            .map(|f| f.display_value().with_unit(&read).to_string().trim_matches(['"', ' ']).to_string())
            .filter(|s| !s.is_empty())
    };
    let mut all = Vec::new();
    if let Some(t) = shown(Tag::DateTimeOriginal).or_else(|| shown(Tag::DateTime)) {
        all.push((tr("Taget", "Taken"), t));
    }
    let camera = match (shown(Tag::Make), shown(Tag::Model)) {
        // "Canon" and "Canon EOS R5"
        (Some(make), Some(model)) if !model.to_lowercase().starts_with(&make.to_lowercase()) => {
            Some(format!("{make} {model}"))
        }
        (make, model) => model.or(make),
    };
    if let Some(c) = camera {
        all.push((tr("Kamera", "Camera"), c));
    }
    if let Some(l) = shown(Tag::LensModel) {
        all.push((tr("Objektiv", "Lens"), l));
    }
    let light: Vec<String> = [
        shown(Tag::ExposureTime),
        shown(Tag::FNumber),
        shown(Tag::PhotographicSensitivity).map(|i| format!("ISO {i}")),
        shown(Tag::FocalLength),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !light.is_empty() {
        all.push((tr("Exponering", "Exposure"), light.join("  ")));
    }
    if let (Some(lat), Some(long)) = (degrees(&read, Tag::GPSLatitude), degrees(&read, Tag::GPSLongitude)) {
        all.push((tr("Plats", "Place"), format!("{lat:.5}, {long:.5}")));
    }
    all
}

/// Degrees, minutes and seconds as one number.
fn degrees(read: &exif::Exif, tag: exif::Tag) -> Option<f64> {
    use exif::{In, Tag, Value};
    let Value::Rational(v) = &read.get_field(tag, In::PRIMARY)?.value else { return None };
    let [d, m, s] = v.as_slice() else { return None };
    let all = d.to_f64() + m.to_f64() / 60.0 + s.to_f64() / 3600.0;
    let side = if tag == Tag::GPSLatitude { Tag::GPSLatitudeRef } else { Tag::GPSLongitudeRef };
    let side = read.get_field(side, In::PRIMARY)?.display_value().to_string();
    all.is_finite().then_some(if side.contains(['S', 'W']) { -all } else { all })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, codecs::gif::GifEncoder};

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ai-picture-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn kinds_that_can_be_opened() {
        let d = folder("kinds");
        let mut im = RgbaImage::from_pixel(40, 20, Rgba([200, 30, 30, 255]));
        im.put_pixel(0, 0, Rgba([0, 0, 255, 255]));
        for ending in ["png", "bmp", "tiff", "qoi", "tga", "webp", "ico"] {
            let p = d.join(format!("a.{ending}"));
            im.save(&p).unwrap();
            let got = open(&p).unwrap();
            assert_eq!(got.size(), (40, 20), "{ending}");
            assert_eq!(got.image.get_pixel(0, 0), &Rgba([0, 0, 255, 255]), "{ending}");
            assert!(got.opaque && got.frames.is_empty(), "{ending}");
        }
        // The name says one thing and the file is another.
        std::fs::copy(d.join("a.png"), d.join("b.jpg")).unwrap();
        assert_eq!(open(&d.join("b.jpg")).unwrap().kind, "PNG");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn drawings_and_animations() {
        let d = folder("moving");
        let svg = d.join("a.svg");
        std::fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="10" height="10" fill="red"/></svg>"#).unwrap();
        let p = open(&svg).unwrap();
        assert_eq!(p.size(), (2400, 1200));
        assert_eq!(p.image.get_pixel(100, 100).0, [255, 0, 0, 255]);
        assert_eq!(p.image.get_pixel(2300, 100).0[3], 0);
        assert!(!p.opaque);

        let gif = d.join("a.gif");
        let mut e = GifEncoder::new(File::create(&gif).unwrap());
        for c in [0, 255] {
            let im = RgbaImage::from_pixel(8, 8, Rgba([c, c, c, 255]));
            e.encode_frame(image::Frame::from_parts(im, 0, 0, image::Delay::from_numer_denom_ms(50, 1))).unwrap();
        }
        drop(e);
        let p = open(&gif).unwrap();
        assert_eq!(p.frames.len(), 2);
        assert_eq!(p.frames[1].1, Duration::from_millis(50));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn what_is_wrong_is_said() {
        let d = folder("wrong");
        let p = d.join("a.png");
        assert!(open(&p).is_err());
        for data in [&b""[..], b"hej", b"\x89PNG\r\n\x1a\nxxxxxxxxxxxx", b"\0\0\0\x18ftypheic\0\0\0\0", b"\0\0\0\x18ftyp"] {
            std::fs::write(&p, data).unwrap();
            assert!(open(&p).is_err(), "{data:?}");
        }
        std::fs::write(&p, b"\0\0\0\x18ftypheic\0\0\0\0").unwrap();
        assert!(open(&p).unwrap_err().contains("HEIC"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
