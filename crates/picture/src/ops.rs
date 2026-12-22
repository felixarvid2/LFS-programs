//! What can be done to a picture. Everything ends up in its pixels: what is
//! hidden is gone, not covered.

use image::{RgbaImage, imageops};
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

/// A place in the picture, in its own pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct At {
    pub x: f32,
    pub y: f32,
}

impl At {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn to(self, o: Self) -> f32 {
        (o.x - self.x).hypot(o.y - self.y)
    }
}

/// A part of the picture, always with whole pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Part {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Part {
    /// Between two corners, inside a picture of this size. None if nothing is left.
    pub fn between(a: At, b: At, (w, h): (u32, u32)) -> Option<Self> {
        let edge = |v: f32, max: u32| v.round().clamp(0.0, max as f32) as u32;
        let (x0, x1) = (edge(a.x.min(b.x), w), edge(a.x.max(b.x), w));
        let (y0, y1) = (edge(a.y.min(b.y), h), edge(a.y.max(b.y), h));
        (x1 > x0 && y1 > y0).then_some(Self { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
    }

    pub fn holds(&self, p: At) -> bool {
        p.x >= self.x as f32
            && p.y >= self.y as f32
            && p.x < (self.x + self.w) as f32
            && p.y < (self.y + self.h) as f32
    }
}

pub type Rgb = [u8; 3];

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Pen(Vec<At>),
    /// Colours what is light and leaves the text black.
    Marker(Vec<At>),
    Arrow(At, At),
    Frame(At, At),
    Ring(At, At),
    /// The upper left corner, and what stands there.
    Text(At, String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// To the right, as many quarters.
    Turn(u8),
    /// As in a mirror on the wall.
    Mirror,
    /// Upside down, as in water.
    Flip,
    Crop(Part),
    Resize(u32, u32),
    Hide(Vec<Part>),
    Draw { shape: Shape, color: Rgb, width: f32 },
}

impl Op {
    pub fn apply(&self, image: &mut RgbaImage) {
        match self {
            Op::Turn(n) => {
                *image = match n % 4 {
                    1 => imageops::rotate90(image),
                    2 => imageops::rotate180(image),
                    3 => imageops::rotate270(image),
                    _ => return,
                }
            }
            Op::Mirror => imageops::flip_horizontal_in_place(image),
            Op::Flip => imageops::flip_vertical_in_place(image),
            Op::Crop(p) => *image = imageops::crop_imm(image, p.x, p.y, p.w, p.h).to_image(),
            Op::Resize(w, h) => {
                let (sw, sh) = image.dimensions();
                let all = (0.0, 0.0, f64::from(sw), f64::from(sh));
                *image = crate::scale::part(image, all, (*w, *h), crate::scale::How::Fine);
            }
            Op::Hide(parts) => {
                let (w, h) = image.dimensions();
                for p in parts {
                    for y in p.y.min(h)..(p.y + p.h).min(h) {
                        for x in p.x.min(w)..(p.x + p.w).min(w) {
                            image.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
                        }
                    }
                }
            }
            Op::Draw { shape: Shape::Text(at, s), color, width } => crate::letters::write(image, *at, s, *color, *width),
            Op::Draw { shape, color, width } => draw(image, shape, *color, *width),
        }
    }

    /// Does the picture no longer show the same thing as the camera saw?
    pub fn removes(&self) -> bool {
        matches!(self, Op::Crop(_) | Op::Hide(_) | Op::Draw { .. })
    }
}

/// How high the letters are, for a line of this width.
pub fn letters(width: f32) -> f32 {
    width * 4.0 + 8.0
}

/// How wide the marker is, for a line of this width.
pub fn marker(width: f32) -> f32 {
    width * 5.0
}

/// A line through all the points, bent softly at each of them.
pub fn bend(points: &[At], mut to: impl FnMut(Bend)) {
    let Some(first) = points.first() else { return };
    to(Bend::Start(*first));
    if points.len() == 1 {
        // A dot
        to(Bend::Line(At::new(first.x + 0.01, first.y)));
        return;
    }
    for w in points.windows(2).skip(1) {
        let middle = At::new((w[0].x + w[1].x) / 2.0, (w[0].y + w[1].y) / 2.0);
        to(Bend::Curve(w[0], middle));
    }
    to(Bend::Line(points[points.len() - 1]));
}

#[derive(Debug, Clone, Copy)]
pub enum Bend {
    Start(At),
    Line(At),
    Curve(At, At),
}

/// An arrow: where its shaft ends, and the three corners of its head.
pub fn arrow(a: At, b: At, width: f32) -> (At, [At; 3]) {
    let long = a.to(b).max(0.01);
    let (dx, dy) = ((b.x - a.x) / long, (b.y - a.y) / long);
    let head = (width * 4.5).min(long);
    let half = head * 0.55;
    let base = At::new(b.x - dx * head, b.y - dy * head);
    // The shaft goes a little into the head, so that no gap is seen.
    let end = At::new(b.x - dx * head * 0.85, b.y - dy * head * 0.85);
    let side = |s: f32| At::new(base.x - dy * half * s, base.y + dx * half * s);
    (end, [b, side(1.0), side(-1.0)])
}

fn draw(image: &mut RgbaImage, shape: &Shape, color: Rgb, width: f32) {
    let mut line = PathBuilder::new();
    let mut fill: Option<Path> = None;
    let mut wide = width;
    match shape {
        Shape::Pen(points) | Shape::Marker(points) => {
            if matches!(shape, Shape::Marker(_)) {
                wide = marker(width);
            }
            bend(points, |b| match b {
                Bend::Start(p) => line.move_to(p.x, p.y),
                Bend::Line(p) => line.line_to(p.x, p.y),
                Bend::Curve(c, p) => line.quad_to(c.x, c.y, p.x, p.y),
            });
        }
        Shape::Arrow(a, b) => {
            let (end, head) = arrow(*a, *b, width);
            line.move_to(a.x, a.y);
            line.line_to(end.x, end.y);
            let mut f = PathBuilder::new();
            f.move_to(head[0].x, head[0].y);
            f.line_to(head[1].x, head[1].y);
            f.line_to(head[2].x, head[2].y);
            f.close();
            fill = f.finish();
        }
        Shape::Frame(a, b) | Shape::Ring(a, b) => {
            let r = tiny_skia::Rect::from_ltrb(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
            let Some(r) = r else { return };
            if matches!(shape, Shape::Frame(..)) { line.push_rect(r) } else { line.push_oval(r) }
        }
        Shape::Text(..) => return,
    }
    let Some(line) = line.finish() else { return };

    // Only the part that is drawn on, or a large photo would take a second.
    let mut b = line.bounds();
    if let Some(f) = fill.as_ref().map(Path::bounds)
        && let Some(both) = tiny_skia::Rect::from_ltrb(
            b.left().min(f.left()), b.top().min(f.top()), b.right().max(f.right()), b.bottom().max(f.bottom()),
        )
    {
        b = both;
    }
    let (w, h) = image.dimensions();
    let pad = wide / 2.0 + 2.0;
    let part = Part::between(At::new(b.left() - pad, b.top() - pad), At::new(b.right() + pad, b.bottom() + pad), (w, h));
    let Some(part) = part else { return };
    let Some(mut map) = Pixmap::new(part.w, part.h) else { return };
    let at = Transform::from_translate(-(part.x as f32), -(part.y as f32));
    let mut paint = Paint { anti_alias: true, blend_mode: BlendMode::SourceOver, ..Paint::default() };
    paint.set_color(Color::from_rgba8(color[0], color[1], color[2], 255));
    let stroke = Stroke { width: wide, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
    map.stroke_path(&line, &paint, &stroke, at, None);
    if let Some(f) = &fill {
        map.fill_path(f, &paint, FillRule::Winding, at, None);
    }
    let marks = matches!(shape, Shape::Marker(_));
    cover(image, (part.x, part.y), (part.w, part.h), color, marks, |x, y| {
        map.pixels()[(y * part.w + x) as usize].alpha()
    });
}

/// Puts one colour on the picture, as much as `much` says for each pixel.
pub fn cover(
    image: &mut RgbaImage, (left, top): (u32, u32), (w, h): (u32, u32), color: Rgb, marks: bool,
    much: impl Fn(u32, u32) -> u8,
) {
    for y in 0..h {
        for x in 0..w {
            let k = u32::from(much(x, y));
            if k == 0 {
                continue;
            }
            let Some(p) = image.get_pixel_mut_checked(left + x, top + y) else { continue };
            let a = u32::from(p.0[3]);
            // What is under and over, both seen: straight alpha.
            let all = k * 255 + a * (255 - k);
            for (c, ink) in p.0.iter_mut().zip(color) {
                let under = u32::from(*c);
                let ink = u32::from(ink);
                // The marker takes away light, like a real one.
                let ink = if marks && a > 0 { ink * under / 255 } else { ink };
                *c = ((ink * k * 255 + under * a * (255 - k) + all / 2) / all) as u8;
            }
            p.0[3] = (all / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const WHITE: Rgba<u8> = Rgba([255; 4]);

    fn paper(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, WHITE)
    }

    #[test]
    fn what_is_hidden_is_gone() {
        let mut im = paper(20, 20);
        im.put_pixel(5, 5, Rgba([9, 8, 7, 100]));
        Op::Hide(vec![Part { x: 4, y: 4, w: 3, h: 3 }, Part { x: 18, y: 18, w: 90, h: 90 }]).apply(&mut im);
        assert_eq!(im.get_pixel(5, 5).0, [0, 0, 0, 255]);
        assert_eq!(im.get_pixel(3, 4), &WHITE);
        assert_eq!(im.get_pixel(7, 6), &WHITE);
        assert_eq!(im.get_pixel(19, 19).0, [0, 0, 0, 255]);
    }

    #[test]
    fn turning_and_cutting() {
        let mut im = paper(4, 2);
        im.put_pixel(0, 0, Rgba([1, 2, 3, 255]));
        Op::Turn(1).apply(&mut im);
        assert_eq!(im.dimensions(), (2, 4));
        assert_eq!(im.get_pixel(1, 0).0, [1, 2, 3, 255]);
        Op::Turn(3).apply(&mut im);
        Op::Mirror.apply(&mut im);
        assert_eq!(im.get_pixel(3, 0).0, [1, 2, 3, 255]);
        Op::Flip.apply(&mut im);
        Op::Crop(Part { x: 2, y: 1, w: 2, h: 1 }).apply(&mut im);
        assert_eq!(im.dimensions(), (2, 1));
        assert_eq!(im.get_pixel(1, 0).0, [1, 2, 3, 255]);
        Op::Resize(8, 4).apply(&mut im);
        assert_eq!(im.dimensions(), (8, 4));
    }

    #[test]
    fn parts_stay_inside() {
        assert_eq!(
            Part::between(At::new(30.0, -5.0), At::new(2.4, 8.6), (20, 20)),
            Some(Part { x: 2, y: 0, w: 18, h: 9 })
        );
        assert_eq!(Part::between(At::new(25.0, 0.0), At::new(30.0, 5.0), (20, 20)), None);
        assert_eq!(Part::between(At::new(f32::NAN, 0.0), At::new(3.0, 5.0), (20, 20)), None);
    }

    #[test]
    fn drawing() {
        let red = [255, 0, 0];
        for shape in [
            Shape::Pen(vec![At::new(10.0, 50.0), At::new(50.0, 50.0), At::new(90.0, 50.0)]),
            Shape::Arrow(At::new(10.0, 50.0), At::new(90.0, 50.0)),
        ] {
            let mut im = paper(100, 100);
            Op::Draw { shape, color: red, width: 6.0 }.apply(&mut im);
            assert_eq!(im.get_pixel(50, 50).0, [255, 0, 0, 255]);
            assert_eq!(im.get_pixel(50, 80), &WHITE);
        }
        for shape in [Shape::Frame(At::new(80.0, 80.0), At::new(20.0, 20.0)), Shape::Ring(At::new(20.0, 20.0), At::new(80.0, 80.0))] {
            let mut im = paper(100, 100);
            Op::Draw { shape, color: red, width: 6.0 }.apply(&mut im);
            assert_eq!(im.get_pixel(50, 20).0, [255, 0, 0, 255]);
            assert_eq!(im.get_pixel(50, 50), &WHITE);
        }
        // The marker leaves black black, and works on nothing at all.
        let mut im = paper(100, 100);
        im.put_pixel(50, 50, Rgba([0, 0, 0, 255]));
        im.put_pixel(40, 50, Rgba([0, 0, 0, 0]));
        let marks = Shape::Marker(vec![At::new(10.0, 50.0), At::new(90.0, 50.0)]);
        Op::Draw { shape: marks, color: [255, 230, 0], width: 4.0 }.apply(&mut im);
        assert_eq!(im.get_pixel(50, 50).0, [0, 0, 0, 255]);
        assert_eq!(im.get_pixel(60, 50).0, [255, 230, 0, 255]);
        assert_eq!(im.get_pixel(40, 50).0, [255, 230, 0, 255]);
        // Far outside, and odd numbers.
        let away = Shape::Pen(vec![At::new(-900.0, -900.0), At::new(-800.0, -900.0)]);
        Op::Draw { shape: away, color: red, width: 4.0 }.apply(&mut im);
        Op::Draw { shape: Shape::Arrow(At::new(5.0, 5.0), At::new(5.0, 5.0)), color: red, width: 4.0 }.apply(&mut im);
        Op::Draw { shape: Shape::Pen(vec![At::new(5.0, 90.0)]), color: red, width: 8.0 }.apply(&mut im);
        assert_eq!(im.get_pixel(5, 90).0, [255, 0, 0, 255]);
    }
}
