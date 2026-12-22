//! Showing a picture: how close, which part, and drawing just that part.

use std::cell::{Cell, RefCell};

use cosmic::iced::{Point, Rectangle, Size, core::image::Handle};
use image::RgbaImage;

use crate::{
    ops::At,
    scale::{self, How},
};

/// The closest: this many of the screen's pixels for one of the picture's.
const CLOSE: f32 = 32.0;

/// Where the picture is on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Its upper left corner.
    pub at: Point,
    /// How long one of its pixels is.
    pub k: f32,
}

impl Place {
    pub fn on_screen(&self, p: At) -> Point {
        Point::new(self.at.x + p.x * self.k, self.at.y + p.y * self.k)
    }

    pub fn in_picture(&self, p: Point) -> At {
        At::new((p.x - self.at.x) / self.k, (p.y - self.at.y) / self.k)
    }
}

/// What was drawn, so that it is not done again.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drawn {
    version: u64,
    place: Place,
    size: Size,
    scale: f32,
}

#[derive(Debug)]
pub struct View {
    /// The screen's pixels for each of the picture's. None fits all of it.
    by: Option<f32>,
    middle: At,
    /// How many of the screen's pixels there are for each of the window's.
    pub scale: f32,
    /// How much room there was when it was last shown.
    pub size: Cell<Size>,
    drawn: RefCell<Option<(Drawn, Handle, Rectangle)>>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            by: None,
            middle: At::default(),
            scale: 1.0,
            size: Cell::new(Size::new(800.0, 600.0)),
            drawn: RefCell::default(),
        }
    }
}

impl View {
    fn fit(&self, (w, h): (u32, u32)) -> f32 {
        let s = self.size.get();
        let k = (s.width * self.scale / w.max(1) as f32).min(s.height * self.scale / h.max(1) as f32);
        // Small pictures keep their size, and icons can still be seen.
        k.clamp(1e-4, 1.0)
    }

    pub fn by(&self, size: (u32, u32)) -> f32 {
        self.by.unwrap_or_else(|| self.fit(size))
    }

    pub fn is_fit(&self) -> bool {
        self.by.is_none()
    }

    /// Is a part of the picture outside?
    pub fn is_cut(&self, size: (u32, u32)) -> bool {
        self.by(size) > self.fit(size) * 1.001
    }

    pub fn place(&self, size: (u32, u32)) -> Place {
        let k = self.by(size) / self.scale;
        let room = self.size.get();
        let along = |room: f32, long: u32, middle: f32| {
            let long = long as f32 * k;
            let at = if long <= room {
                (room - long) / 2.0
            } else {
                (room / 2.0 - middle * k).clamp(room - long, 0.0)
            };
            // On whole pixels, or everything becomes blurred.
            (at * self.scale).round() / self.scale
        };
        Place { at: Point::new(along(room.width, size.0, self.middle.x), along(room.height, size.1, self.middle.y)), k }
    }

    pub fn all(&mut self) {
        self.by = None;
    }

    /// So many times closer. The place in the picture stays under the pointer.
    pub fn closer(&mut self, times: f32, under: Option<Point>, size: (u32, u32)) {
        let to = (self.by(size) * times).clamp(self.fit(size).min(1.0) * 0.999, CLOSE);
        self.set(to, under, size);
    }

    pub fn set(&mut self, by: f32, under: Option<Point>, size: (u32, u32)) {
        let room = self.size.get();
        let under = under.unwrap_or(Point::new(room.width / 2.0, room.height / 2.0));
        let same = self.place(size).in_picture(under);
        self.by = (by > self.fit(size) * 1.001).then_some(by);
        if let (None, true) = (self.by, by >= 1.0) {
            // 100 % of something that fits is the same as all of it.
            return;
        }
        let k = self.by(size) / self.scale;
        self.middle = At::new(same.x + (room.width / 2.0 - under.x) / k, same.y + (room.height / 2.0 - under.y) / k);
        self.inside(size);
    }

    /// Moves the picture so far on the screen.
    pub fn pan(&mut self, x: f32, y: f32, size: (u32, u32)) {
        let k = self.by(size) / self.scale;
        self.middle = At::new(self.middle.x - x / k, self.middle.y - y / k);
        self.inside(size);
    }

    /// The middle never goes further than to where the edge is seen, so that
    /// turning back is felt at once.
    fn inside(&mut self, size: (u32, u32)) {
        let k = self.by(size) / self.scale;
        let room = self.size.get();
        let along = |v: f32, room: f32, long: u32| {
            let half = (room / 2.0 / k).min(long as f32 / 2.0);
            v.clamp(half, long as f32 - half)
        };
        self.middle = At::new(along(self.middle.x, room.width, size.0), along(self.middle.y, room.height, size.1));
    }

    /// The part that is seen, exactly as large as on the screen, and where it goes.
    pub fn seen(&self, image: &RgbaImage, opaque: bool, version: u64) -> Option<(Handle, Rectangle)> {
        let (w, h) = image.dimensions();
        let room = self.size.get();
        let now = Drawn { version, place: self.place((w, h)), size: room, scale: self.scale };
        if let Some((was, handle, to)) = &*self.drawn.borrow()
            && *was == now
        {
            return Some((handle.clone(), *to));
        }
        let by = now.place.k * self.scale;
        // Along one side: from which of the screen's pixels, how many, and
        // from where in the picture.
        let along = |at: f32, long: u32, room: f32| {
            let at = (at * self.scale).round();
            let end = (at + long as f32 * by).round().max(at + 1.0).min((room * self.scale).ceil());
            let from = at.max(0.0);
            (from, end - from, (from - at) / by)
        };
        let (left, wide, x) = along(now.place.at.x, w, room.width);
        let (top, high, y) = along(now.place.at.y, h, room.height);
        if wide < 1.0 || high < 1.0 {
            return None;
        }
        let part = (f64::from(x), f64::from(y), f64::from(wide / by), f64::from(high / by));
        let how = if by >= 3.0 { How::Squares } else { How::Fast };
        let mut shown = scale::part(image, part, (wide as u32, high as u32), how);
        if !opaque {
            squares(&mut shown, (left as u32, top as u32), (8.0 * self.scale) as u32);
        }
        let to = Rectangle::new(
            Point::new(left / self.scale, top / self.scale),
            Size::new(wide / self.scale, high / self.scale),
        );
        let handle = Handle::from_rgba(shown.width(), shown.height(), shown.into_raw());
        *self.drawn.borrow_mut() = Some((now, handle.clone(), to));
        Some((handle, to))
    }
}

/// Squares behind what can be seen through.
fn squares(image: &mut RgbaImage, (left, top): (u32, u32), side: u32) {
    let side = side.max(4);
    for (x, y, p) in image.enumerate_pixels_mut() {
        let a = u32::from(p.0[3]);
        if a == 255 {
            continue;
        }
        let back = if ((x + left) / side + (y + top) / side).is_multiple_of(2) { 150 } else { 110 };
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * a + back * (255 - a)) / 255) as u8;
        }
        p.0[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTO: (u32, u32) = (4000, 2000);

    fn view() -> View {
        let v = View::default();
        v.size.set(Size::new(1000.0, 1000.0));
        v
    }

    #[test]
    fn it_fits_and_comes_closer() {
        let mut v = view();
        assert_eq!(v.place(PHOTO), Place { at: Point::new(0.0, 250.0), k: 0.25 });
        assert!(!v.is_cut(PHOTO));
        // The place under the pointer stays there.
        let under = Point::new(700.0, 500.0);
        let at = v.place(PHOTO).in_picture(under);
        v.closer(4.0, Some(under), PHOTO);
        assert!(v.is_cut(PHOTO));
        let now = v.place(PHOTO).in_picture(under);
        assert!(at.to(now) < 1.0, "{at:?} {now:?}");
        // And back again until all of it is seen.
        v.closer(0.01, Some(under), PHOTO);
        assert!(v.is_fit());
        v.closer(1e9, None, PHOTO);
        assert_eq!(v.by(PHOTO), CLOSE);
    }

    #[test]
    fn it_does_not_leave_the_window() {
        let mut v = view();
        v.set(1.0, None, PHOTO);
        v.pan(-1e6, 1e6, PHOTO);
        assert_eq!(v.place(PHOTO).at, Point::new(-3000.0, 0.0));
        v.pan(10.0, 0.0, PHOTO);
        assert_eq!(v.place(PHOTO).at, Point::new(-2990.0, 0.0));
        // A small one keeps its size, in the middle.
        v.all();
        assert_eq!(v.place((100, 100)), Place { at: Point::new(450.0, 450.0), k: 1.0 });
    }

    #[test]
    fn as_many_pixels_as_on_the_screen() {
        let mut v = view();
        v.scale = 1.5;
        v.size.set(Size::new(333.3, 201.7));
        let im = RgbaImage::new(1000, 701);
        for by in [0.0, 0.9, 1.0, 7.3] {
            if by > 0.0 {
                v.set(by, None, im.dimensions());
            }
            let (handle, to) = v.seen(&im, false, 1).unwrap();
            let Handle::Rgba { width, height, .. } = handle else { panic!() };
            assert!((to.width * 1.5 - width as f32).abs() < 0.01 && (to.height * 1.5 - height as f32).abs() < 0.01);
            assert!(to.width <= 334.0 && to.height <= 202.4, "{to:?}");
            assert_eq!(v.seen(&im, false, 1).unwrap().1, to);
        }
    }
}
