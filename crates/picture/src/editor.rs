//! A picture that can be looked at closely, drawn on, cut and read. The
//! screenshot program and the viewer put it in their windows.

use std::{collections::BTreeSet, sync::Arc};

use ai_shared::{
    clip,
    style::{self, chip, named, soft_one, tool as button_for},
    words::{number, tr},
    work::apart,
};
use cosmic::{
    Element, Renderer, Task, Theme,
    iced::{
        Alignment, Color, Length, Point, Rectangle, Size, Vector, keyboard,
        keyboard::key::Named,
        mouse::{self, Interaction, ScrollDelta},
        widget::{
            canvas::{self, Action, Event, Fill, Geometry, LineCap, LineJoin, LineDash, Path, Stroke},
            column, row,
        },
    },
    theme,
    widget::{self, button, container, flex_row, icon, space, text_input},
};
use image::RgbaImage;

use crate::{
    ocr::{self, Word},
    ops::{At, Bend, Op, Part, Rgb, Shape, arrow, bend, letters, marker},
    read::Picture,
    view::{Place, View},
};

const HIDE: &[u8] = include_bytes!("../icons/hide.svg");
const READ: &[u8] = include_bytes!("../icons/read.svg");
const TEXT: &str = "picture-text";

const COLORS: [(Rgb, &str, &str); 6] = [
    ([0xe5, 0x2d, 0x38], "Röd", "Red"),
    ([0xff, 0xd6, 0x0a], "Gul", "Yellow"),
    ([0x2f, 0xb3, 0x5c], "Grön", "Green"),
    ([0x2f, 0x7d, 0xf6], "Blå", "Blue"),
    ([0x10, 0x10, 0x10], "Svart", "Black"),
    ([0xff, 0xff, 0xff], "Vit", "White"),
];
/// How wide the lines are in a picture whose longest side is 1600 pixels.
const WIDTHS: [f32; 3] = [3.0, 5.0, 9.0];
/// This near an edge is on it.
const NEAR: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Look,
    Crop,
    Pen,
    Marker,
    Arrow,
    Frame,
    Ring,
    Text,
    Hide,
    Read,
}

impl Tool {
    fn draws(self) -> bool {
        matches!(self, Self::Pen | Self::Marker | Self::Arrow | Self::Frame | Self::Ring | Self::Text)
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Down(Point),
    /// The middle button, or the pointer when it holds the picture.
    Hold(Point),
    Move(Point),
    Up,
    Twice(Point),
    Scroll(ScrollDelta, Point, bool),
    Tool(Tool),
    Color(usize),
    Width(usize),
    Ratio(Option<(u16, u16)>),
    Do(Op),
    Crop,
    Undo,
    Redo,
    Typed(String),
    TypedAll,
    Read,
    /// Which version of the picture was read, and what was in it.
    Words(u64, Result<Vec<Word>, String>),
    CopyWords,
    Copied(Result<(), String>),
    HideFound,
    Closer(f32),
    Actual,
    All,
    Leave,
}

/// What the pointer is doing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Grip {
    #[default]
    Nothing,
    Holding(Point),
    Drawing,
    /// The corner that stays, for a new part.
    Cutting(At),
    /// Which edges follow: left, top, right, bottom.
    Edges(bool, bool, bool, bool),
    /// From the pointer to the part's corner.
    Moving(f32, f32),
    Hiding(At, At),
    /// From this word.
    Picking(usize),
}

#[derive(Debug, Default)]
enum Words {
    #[default]
    None,
    Reading,
    Found(Vec<Word>),
    Failed(String),
}

pub struct Editor {
    first: Picture,
    now: Arc<RgbaImage>,
    opaque: bool,
    /// Another number each time the picture looks different.
    version: u64,
    done: Vec<Op>,
    undone: Vec<Op>,
    /// How many of `done` were there when it was saved.
    saved: Option<usize>,
    pub view: View,
    pub tool: Tool,
    color: usize,
    /// The marker is yellow until something else is chosen for it.
    marker: usize,
    width: usize,
    grip: Grip,
    shape: Option<Shape>,
    typing: Option<(At, String)>,
    crop: (At, At),
    ratio: Option<(u16, u16)>,
    words: Words,
    /// Has somebody asked for what should be hidden?
    looking: bool,
    /// The first and the last word that are chosen.
    picked: Option<(usize, usize)>,
    /// What should perhaps be hidden, and which of it that should not.
    found: Vec<Part>,
    not: BTreeSet<usize>,
    copied: bool,
    pub notice: Option<String>,
}

impl Editor {
    pub fn new(picture: Picture) -> Self {
        let now = picture.image.clone();
        let mut e = Self {
            opaque: picture.opaque,
            first: picture,
            now,
            version: 0,
            done: Vec::new(),
            undone: Vec::new(),
            saved: Some(0),
            view: View::default(),
            tool: Tool::Look,
            color: 0,
            marker: 1,
            width: 1,
            grip: Grip::Nothing,
            shape: None,
            typing: None,
            crop: Default::default(),
            ratio: None,
            words: Words::None,
            looking: false,
            picked: None,
            found: Vec::new(),
            not: BTreeSet::new(),
            copied: false,
            notice: None,
        };
        e.touched();
        e
    }

    /// Another picture in the same window: the tool and the colours stay.
    pub fn show(&mut self, picture: Picture) {
        let scale = self.view.scale;
        let size = self.view.size.get();
        let (tool, color, marker, width) = (self.tool, self.color, self.marker, self.width);
        *self = Self::new(picture);
        self.view.scale = scale;
        self.view.size.set(size);
        (self.tool, self.color, self.marker, self.width) = (tool, color, marker, width);
    }

    pub fn first(&self) -> &Picture {
        &self.first
    }

    pub fn image(&self) -> &Arc<RgbaImage> {
        &self.now
    }

    pub fn size(&self) -> (u32, u32) {
        self.now.dimensions()
    }

    /// Is there something that would be lost?
    pub fn changed(&self) -> bool {
        self.saved != Some(self.done.len()) || self.typing.as_ref().is_some_and(|(_, s)| !s.trim().is_empty())
    }

    pub fn edited(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn was_saved(&mut self) {
        self.saved = Some(self.done.len());
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty() || self.typing.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// One of an animation's pictures.
    pub fn frame(&mut self, image: Arc<RgbaImage>) {
        self.now = image;
        self.version += 1;
    }

    /// What the camera wrote, if it should stay in the file. When something
    /// has been hidden, where and when it was taken is hidden too.
    pub fn exif(&self) -> Option<Arc<Vec<u8>>> {
        let hides = self.done.iter().any(|o| matches!(o, Op::Hide(_)));
        self.first.exif.clone().filter(|_| !hides)
    }

    /// The picture as it is to be saved or copied. What is begun is done
    /// first: a part that is marked, letters that are written, and above all
    /// what is marked to be hidden.
    pub fn finish(&mut self) -> Arc<RgbaImage> {
        self.write();
        self.hide_found();
        if self.tool == Tool::Crop {
            self.cut();
        }
        self.now.clone()
    }

    // --- changes --------------------------------------------------------------------

    /// A colour's line as wide as it should be in this picture.
    fn line(&self) -> f32 {
        let (w, h) = self.size();
        WIDTHS[self.width] * (w.max(h) as f32 / 1600.0).max(0.6)
    }

    fn ink(&self) -> Rgb {
        COLORS[if self.tool == Tool::Marker { self.marker } else { self.color }].0
    }

    /// The picture looks different: what was read in it is no longer true.
    fn touched(&mut self) {
        self.version += 1;
        self.words = Words::None;
        self.looking = false;
        self.picked = None;
        self.found.clear();
        self.not.clear();
        self.grip = Grip::Nothing;
        self.shape = None;
        self.whole();
    }

    /// The whole picture is marked.
    fn whole(&mut self) {
        let (w, h) = self.size();
        self.crop = (At::default(), At::new(w as f32, h as f32));
        self.ratio = None;
    }

    fn is_whole(&self) -> bool {
        let (w, h) = self.size();
        self.crop_part().is_none_or(|p| (p.w, p.h) == (w, h))
    }

    fn crop_part(&self) -> Option<Part> {
        Part::between(self.crop.0, self.crop.1, self.size())
    }

    pub fn apply(&mut self, op: Op) {
        if self.saved.is_some_and(|s| s > self.done.len()) {
            // What was saved can no longer be reached.
            self.saved = None;
        }
        self.undone.clear();
        self.perform(op);
    }

    fn perform(&mut self, op: Op) {
        op.apply(Arc::make_mut(&mut self.now));
        self.done.push(op);
        if !self.opaque {
            self.opaque = crate::read::opaque(&self.now);
        }
        self.touched();
    }

    fn undo(&mut self) {
        if self.typing.take().is_some() {
            return;
        }
        let Some(op) = self.done.pop() else { return };
        // The turns can be turned back, and that is quicker.
        let back = match op {
            Op::Turn(n) => Some(Op::Turn(4 - n % 4)),
            Op::Mirror | Op::Flip => Some(op.clone()),
            _ => None,
        };
        if let Some(back) = back {
            back.apply(Arc::make_mut(&mut self.now));
        } else {
            self.now = self.first.image.clone();
            self.opaque = self.first.opaque;
            for op in &self.done {
                op.apply(Arc::make_mut(&mut self.now));
            }
        }
        self.undone.push(op);
        self.touched();
    }

    fn write(&mut self) {
        if let Some((at, s)) = self.typing.take()
            && !s.trim().is_empty()
        {
            let (color, width) = (self.ink(), self.line());
            self.apply(Op::Draw { shape: Shape::Text(at, s.trim_end().into()), color, width });
        }
    }

    fn cut(&mut self) {
        if let Some(p) = self.crop_part().filter(|_| !self.is_whole()) {
            self.apply(Op::Crop(p));
            self.view.all();
        }
    }

    /// The parts that are marked to be hidden.
    fn chosen(&self) -> Vec<Part> {
        self.found.iter().enumerate().filter(|(i, _)| !self.not.contains(i)).map(|(_, p)| *p).collect()
    }

    fn hide_found(&mut self) {
        let parts = self.chosen();
        if !parts.is_empty() {
            self.apply(Op::Hide(parts));
        }
    }

    fn read(&mut self) -> Task<Message> {
        match &self.words {
            Words::None | Words::Failed(_) => {}
            Words::Reading => return Task::none(),
            Words::Found(_) => {
                self.look();
                return Task::none();
            }
        }
        self.words = Words::Reading;
        let (image, version) = (self.now.clone(), self.version);
        apart(move || ocr::read(&image), move |w| Message::Words(version, w))
    }

    /// Marks what should perhaps be hidden.
    fn look(&mut self) {
        if let (Words::Found(w), true) = (&self.words, self.looking) {
            self.found = ocr::sensitive(w);
            self.not.clear();
        }
    }

    fn picked_words(&self) -> Option<&[Word]> {
        match (&self.words, self.picked) {
            (Words::Found(w), Some((a, b))) => w.get(a.min(b)..=a.max(b)),
            _ => None,
        }
    }

    // --- the pointer ----------------------------------------------------------------

    pub fn place(&self) -> Place {
        self.view.place(self.size())
    }

    /// The edges of the marked part that are under the pointer.
    fn edges(&self, p: Point) -> Option<(bool, bool, bool, bool)> {
        let place = self.place();
        let (a, b) = (place.on_screen(self.crop.0), place.on_screen(self.crop.1));
        let near = |v: f32, edge: f32| (v - edge).abs() <= NEAR;
        let along = |v: f32, a: f32, b: f32| v >= a - NEAR && v <= b + NEAR;
        if !along(p.x, a.x, b.x) || !along(p.y, a.y, b.y) {
            return None;
        }
        // When it is so small that both are near, the last one is taken.
        let (r, d) = (near(p.x, b.x), near(p.y, b.y));
        let e = (near(p.x, a.x) && !r, near(p.y, a.y) && !d, r, d);
        (e.0 || e.1 || e.2 || e.3).then_some(e)
    }

    fn down(&mut self, p: Point) -> Task<Message> {
        self.notice = None;
        let at = self.place().in_picture(p);
        match self.tool {
            Tool::Look => self.grip = Grip::Holding(p),
            Tool::Crop => {
                self.grip = if let Some((l, t, r, b)) = self.edges(p) {
                    Grip::Edges(l, t, r, b)
                } else if !self.is_whole() && self.crop_part().is_some_and(|c| c.holds(at)) {
                    Grip::Moving(self.crop.0.x - at.x, self.crop.0.y - at.y)
                } else {
                    Grip::Cutting(self.inside(at))
                };
            }
            Tool::Pen => self.begin(Shape::Pen(vec![at])),
            Tool::Marker => self.begin(Shape::Marker(vec![at])),
            Tool::Arrow => self.begin(Shape::Arrow(at, at)),
            Tool::Frame => self.begin(Shape::Frame(at, at)),
            Tool::Ring => self.begin(Shape::Ring(at, at)),
            Tool::Text => {
                self.write();
                // The letters stand where one points, not below.
                self.typing = Some((At::new(at.x, at.y - letters(self.line()) * 0.65), String::new()));
                return text_input::focus(widget::Id::new(TEXT));
            }
            Tool::Hide => {
                if let Some(i) = self.found.iter().position(|f| f.holds(at)) {
                    if !self.not.remove(&i) {
                        self.not.insert(i);
                    }
                } else {
                    self.grip = Grip::Hiding(at, at);
                }
            }
            Tool::Read => {
                if let Words::Found(w) = &self.words {
                    self.picked = None;
                    self.copied = false;
                    if let Some(i) = ocr::nearest(w, at) {
                        self.grip = Grip::Picking(i);
                    }
                }
            }
        }
        Task::none()
    }

    fn begin(&mut self, s: Shape) {
        self.shape = Some(s);
        self.grip = Grip::Drawing;
    }

    fn inside(&self, p: At) -> At {
        let (w, h) = self.size();
        At::new(p.x.clamp(0.0, w as f32), p.y.clamp(0.0, h as f32))
    }

    fn moved(&mut self, p: Point) {
        let at = self.place().in_picture(p);
        let near = self.inside(at);
        let step = 1.5 / self.place().k;
        match self.grip {
            Grip::Nothing => {}
            Grip::Holding(from) => {
                self.view.pan(p.x - from.x, p.y - from.y, self.size());
                self.grip = Grip::Holding(p);
            }
            Grip::Drawing => match &mut self.shape {
                Some(Shape::Pen(v) | Shape::Marker(v)) => {
                    if v.last().is_none_or(|l| l.to(at) >= step) {
                        v.push(at);
                    }
                }
                Some(Shape::Arrow(_, b) | Shape::Frame(_, b) | Shape::Ring(_, b)) => *b = at,
                _ => {}
            },
            Grip::Cutting(from) => {
                let to = self.kept(from, near);
                self.crop = (At::new(from.x.min(to.x), from.y.min(to.y)), At::new(from.x.max(to.x), from.y.max(to.y)));
            }
            Grip::Edges(l, t, r, b) => {
                let (mut from, mut to) = self.crop;
                if l { from.x = near.x.min(to.x - 1.0) }
                if t { from.y = near.y.min(to.y - 1.0) }
                if r { to.x = near.x.max(from.x + 1.0) }
                if b { to.y = near.y.max(from.y + 1.0) }
                if self.ratio.is_some() {
                    // The corner across, or the upper left one, stays.
                    let still = At::new(if l { to.x } else { from.x }, if t { to.y } else { from.y });
                    let away = At::new(if l { from.x } else { to.x }, if t { from.y } else { to.y });
                    let away = self.kept_by(still, away, (l || r, t || b));
                    from = At::new(still.x.min(away.x), still.y.min(away.y));
                    to = At::new(still.x.max(away.x), still.y.max(away.y));
                }
                self.crop = (from, to);
            }
            Grip::Moving(dx, dy) => {
                let (w, h) = self.size();
                let (a, b) = self.crop;
                let long = (b.x - a.x, b.y - a.y);
                let from = At::new(
                    (at.x + dx).clamp(0.0, (w as f32 - long.0).max(0.0)),
                    (at.y + dy).clamp(0.0, (h as f32 - long.1).max(0.0)),
                );
                self.crop = (from, At::new(from.x + long.0, from.y + long.1));
            }
            Grip::Hiding(from, _) => self.grip = Grip::Hiding(from, at),
            Grip::Picking(from) => {
                if let Words::Found(w) = &self.words {
                    self.picked = ocr::nearest(w, at).map(|to| (from, to));
                }
            }
        }
    }

    /// The corner that gives the chosen proportions, inside the picture.
    fn kept(&self, still: At, to: At) -> At {
        self.kept_by(still, to, (true, true))
    }

    fn kept_by(&self, still: At, to: At, (wide, high): (bool, bool)) -> At {
        let Some((rw, rh)) = self.ratio else { return to };
        let ratio = f32::from(rw) / f32::from(rh);
        let (size_w, size_h) = self.size();
        let (dx, dy) = (to.x - still.x, to.y - still.y);
        let (sx, sy) = (if dx < 0.0 { -1.0 } else { 1.0 }, if dy < 0.0 { -1.0 } else { 1.0 });
        let w = match (wide, high) {
            (true, false) => dx.abs(),
            (false, true) => dy.abs() * ratio,
            _ => dx.abs().max(dy.abs() * ratio),
        };
        let room = |s: f32, v: f32, max: u32| if s < 0.0 { v } else { max as f32 - v };
        let w = w.min(room(sx, still.x, size_w)).min(room(sy, still.y, size_h) * ratio).max(1.0);
        At::new(still.x + sx * w, still.y + sy * w / ratio)
    }

    fn up(&mut self) {
        match std::mem::take(&mut self.grip) {
            Grip::Drawing => {
                let Some(shape) = self.shape.take() else { return };
                let small = 3.0 / self.place().k;
                let seen = match &shape {
                    Shape::Arrow(a, b) => a.to(*b) > small,
                    Shape::Frame(a, b) | Shape::Ring(a, b) => (a.x - b.x).abs() > small && (a.y - b.y).abs() > small,
                    _ => true,
                };
                if seen {
                    let (color, width) = (self.ink(), self.line());
                    self.apply(Op::Draw { shape, color, width });
                }
            }
            Grip::Cutting(_) => {
                // A press beside it, or a slip: everything again.
                let small = 8.0 / self.place().k;
                let (a, b) = self.crop;
                if b.x - a.x < small || b.y - a.y < small {
                    let ratio = self.ratio;
                    self.whole();
                    self.ratio = ratio;
                }
            }
            Grip::Hiding(a, b) => {
                let small = 3.0 / self.place().k;
                if (a.x - b.x).abs() > small
                    && (a.y - b.y).abs() > small
                    && let Some(p) = Part::between(a, b, self.size())
                {
                    // What was found stays marked while other things are hidden.
                    let (found, not) = (std::mem::take(&mut self.found), std::mem::take(&mut self.not));
                    let looking = self.looking;
                    self.apply(Op::Hide(vec![p]));
                    (self.found, self.not, self.looking) = (found, not, looking);
                }
            }
            _ => {}
        }
    }

    // --- messages -------------------------------------------------------------------

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Down(p) => return self.down(p),
            Message::Hold(p) => self.grip = Grip::Holding(p),
            Message::Move(p) => self.moved(p),
            Message::Up => self.up(),
            Message::Twice(p) => {
                let size = self.size();
                if self.view.is_cut(size) {
                    self.view.all();
                } else {
                    let to = if self.view.by(size) < 0.999 { 1.0 } else { 2.0 };
                    self.view.set(to, Some(p), size);
                }
            }
            Message::Scroll(delta, p, ctrl) => {
                let size = self.size();
                match delta {
                    // A wheel comes closer, two fingers move the picture.
                    ScrollDelta::Lines { y, .. } => self.view.closer(1.2_f32.powf(y.clamp(-4.0, 4.0)), Some(p), size),
                    ScrollDelta::Pixels { x, y } if !ctrl && self.view.is_cut(size) => self.view.pan(x, y, size),
                    ScrollDelta::Pixels { y, .. } => self.view.closer(1.004_f32.powf(y.clamp(-150.0, 150.0)), Some(p), size),
                }
            }
            Message::Tool(t) => {
                self.write();
                let t = if t == self.tool { Tool::Look } else { t };
                if self.tool == Tool::Hide && t != Tool::Hide {
                    self.found.clear();
                    self.not.clear();
                    self.looking = false;
                }
                self.tool = t;
                self.grip = Grip::Nothing;
                self.shape = None;
                self.picked = None;
                self.whole();
                if t == Tool::Read {
                    return self.read();
                }
            }
            Message::Color(i) => {
                if self.tool == Tool::Marker { self.marker = i } else { self.color = i }
                return self.focus();
            }
            Message::Width(i) => {
                self.width = i;
                return self.focus();
            }
            Message::Ratio(r) => {
                self.whole();
                self.ratio = r;
                if r.is_some() {
                    // The largest one, in the middle.
                    let (w, h) = self.size();
                    let to = self.kept_by(At::default(), At::new(w as f32, 0.0), (true, false));
                    let (dx, dy) = ((w as f32 - to.x) / 2.0, (h as f32 - to.y) / 2.0);
                    self.crop = (At::new(dx, dy), At::new(to.x + dx, to.y + dy));
                }
            }
            Message::Do(op) => {
                self.write();
                self.apply(op);
                if self.tool == Tool::Read {
                    return self.read();
                }
            }
            Message::Crop => {
                self.cut();
                self.tool = Tool::Look;
            }
            Message::Undo => {
                self.undo();
                if self.tool == Tool::Read {
                    return self.read();
                }
            }
            Message::Redo => {
                self.write();
                if let Some(op) = self.undone.pop() {
                    self.perform(op);
                }
            }
            Message::Typed(s) => {
                if let Some((_, t)) = &mut self.typing {
                    *t = s;
                }
            }
            Message::TypedAll => self.write(),
            Message::Read => {
                self.looking = self.tool == Tool::Hide;
                return self.read();
            }
            Message::Words(version, words) => {
                if version != self.version {
                    // It was changed meanwhile: read it again, if it is still wanted.
                    if self.tool == Tool::Read {
                        self.words = Words::None;
                        return self.read();
                    }
                    return Task::none();
                }
                self.words = match words {
                    Ok(w) => Words::Found(w),
                    Err(e) => Words::Failed(e),
                };
                self.look();
            }
            Message::CopyWords => {
                let words = match (&self.words, self.picked_words()) {
                    (_, Some(w)) => ocr::text(w),
                    (Words::Found(w), None) => ocr::text(w),
                    _ => return Task::none(),
                };
                return apart(move || clip::copy(&clip::text(&words)), Message::Copied);
            }
            Message::Copied(Ok(())) => self.copied = true,
            Message::Copied(Err(e)) => {
                self.notice = Some(format!("{} {e}", tr("Kunde inte kopiera:", "Could not copy:")));
            }
            Message::HideFound => self.hide_found(),
            Message::Closer(times) => {
                let size = self.size();
                self.view.closer(times, None, size);
            }
            Message::Actual => {
                let size = self.size();
                self.view.set(1.0, None, size);
            }
            Message::All => self.view.all(),
            Message::Leave => {
                if self.typing.take().is_none() {
                    if self.grip != Grip::Nothing || self.shape.is_some() {
                        self.grip = Grip::Nothing;
                        self.shape = None;
                    } else {
                        self.tool = Tool::Look;
                        self.found.clear();
                        self.looking = false;
                    }
                }
            }
        }
        Task::none()
    }

    fn focus(&self) -> Task<Message> {
        if self.typing.is_some() { text_input::focus(widget::Id::new(TEXT)) } else { Task::none() }
    }

    /// Does Escape do something here, or is it for the window?
    pub fn is_busy(&self) -> bool {
        self.tool != Tool::Look || self.typing.is_some()
    }

    /// What a key does to the picture.
    pub fn key(&self, key: &keyboard::Key, with: keyboard::Modifiers) -> Option<Message> {
        use keyboard::Key;
        if self.typing.is_some() {
            return match key {
                Key::Named(Named::Escape) => Some(Message::Leave),
                Key::Character(c) if with.control() && c.as_str() == "z" => Some(Message::Undo),
                _ => None,
            };
        }
        match key {
            Key::Character(c) if with.control() => match (c.to_lowercase().as_str(), with.shift()) {
                ("z", false) => Some(Message::Undo),
                ("z", true) | ("y", _) => Some(Message::Redo),
                ("c", false) if self.tool == Tool::Read && matches!(self.words, Words::Found(_)) => {
                    Some(Message::CopyWords)
                }
                ("+" | "=", _) => Some(Message::Closer(1.25)),
                ("-", _) => Some(Message::Closer(0.8)),
                ("0", _) => Some(Message::All),
                ("1", _) => Some(Message::Actual),
                _ => None,
            },
            Key::Character(c) if !with.alt() && !with.logo() => match c.as_str() {
                "+" | "=" => Some(Message::Closer(1.25)),
                "-" => Some(Message::Closer(0.8)),
                "0" => Some(Message::All),
                "1" => Some(Message::Actual),
                "r" => Some(Message::Do(Op::Turn(1))),
                "R" => Some(Message::Do(Op::Turn(3))),
                _ => None,
            },
            Key::Named(Named::Enter) if self.tool == Tool::Crop && !self.is_whole() => Some(Message::Crop),
            Key::Named(Named::Enter) if self.tool == Tool::Hide && !self.chosen().is_empty() => Some(Message::HideFound),
            Key::Named(Named::Escape) if self.is_busy() => Some(Message::Leave),
            _ => None,
        }
    }

    // --- what is seen ---------------------------------------------------------------

    /// The picture, as large as there is room for.
    pub fn picture(&self) -> Element<'_, Message> {
        let sheet = widget::canvas(Sheet(self)).width(Length::Fill).height(Length::Fill);
        // A layer of its own: within one, pictures are painted over lines.
        let over = widget::canvas(Over(self)).width(Length::Fill).height(Length::Fill);
        cosmic::iced::widget::stack![sheet, over].into()
    }

    /// The tools, and what can be chosen for the one that is used.
    pub fn tools(&self) -> Element<'_, Message> {
        let one = |t: Tool, icon: icon::Icon, label: &'static str| {
            button_for(icon, 36.0, label, self.tool == t, Some(Message::Tool(t)))
        };
        let turn = |icon: &'static str, label: &'static str, op: Op| {
            button_for(named(icon, 16), 36.0, label, false, Some(Message::Do(op)))
        };
        let gap = || space::horizontal().width(6);
        let tools = vec![
            one(Tool::Crop, named("image-crop-rotate-symbolic", 16), tr("Beskär", "Crop")),
            turn("object-rotate-left-symbolic", tr("Rotera åt vänster", "Turn left"), Op::Turn(3)),
            turn("object-rotate-right-symbolic", tr("Rotera åt höger", "Turn right"), Op::Turn(1)),
            turn("object-flip-horizontal-symbolic", tr("Spegelvänd", "Mirror"), Op::Mirror),
            gap().into(),
            one(Tool::Pen, named("pencil-symbolic", 16), tr("Rita", "Draw")),
            one(Tool::Marker, named("text-highlight-symbolic", 16), tr("Stryk över med färg", "Highlight")),
            one(Tool::Arrow, named("insert-arrow-symbolic", 16), tr("Pil", "Arrow")),
            one(Tool::Frame, named("insert-rectangle-symbolic", 16), tr("Ram", "Frame")),
            one(Tool::Ring, named("insert-ellipse-symbolic", 16), tr("Ring", "Ring")),
            one(Tool::Text, named("insert-text-symbolic", 16), tr("Skriv", "Write")),
            gap().into(),
            one(Tool::Hide, style::symbol(HIDE, 16), tr("Dölj känsliga delar", "Hide what is private")),
            one(Tool::Read, style::symbol(READ, 16), tr("Läs text", "Read text")),
        ];
        let tools = flex_row(tools).column_spacing(2).row_spacing(2);
        column![container(self.choices()).height(38).align_y(Alignment::Center), tools]
            .spacing(4)
            .align_x(Alignment::Center)
            .into()
    }

    fn choices(&self) -> Element<'_, Message> {
        let line = row![].spacing(6).align_y(Alignment::Center);
        let say = |s: &'static str| soft_one::<Message>(s);
        let press = |s: &'static str, m: Option<Message>| button::suggested(s).on_press_maybe(m);
        match self.tool {
            Tool::Look => {
                let (w, h) = self.size();
                line.push(soft_one(format!(
                    "{w} × {h}  ·  {} %",
                    number(f64::from((self.view.by((w, h)) * 100.0).round()), 0)
                )))
                .into()
            }
            Tool::Crop => {
                let ratios = [None, Some((1, 1)), Some((4, 3)), Some((3, 2)), Some((16, 9)), Some((9, 16))];
                let mut line = line;
                for r in ratios {
                    let label = r.map_or_else(|| tr("Fritt", "Free").to_string(), |(w, h)| format!("{w}:{h}"));
                    line = line.push(chip(label, self.ratio == r, Message::Ratio(r)));
                }
                line.push(press(tr("Beskär", "Crop"), (!self.is_whole()).then_some(Message::Crop))).into()
            }
            t if t.draws() => {
                let chosen = if t == Tool::Marker { self.marker } else { self.color };
                let mut line = line;
                for (i, (c, sv, en)) in COLORS.into_iter().enumerate() {
                    line = line.push(swatch(c, tr(sv, en), i == chosen, Message::Color(i)));
                }
                line = line.push(space::horizontal().width(6));
                for (i, (size, sv, en)) in
                    [(5.0, "Smalt", "Thin"), (9.0, "Mellan", "Medium"), (14.0, "Brett", "Wide")].into_iter().enumerate()
                {
                    line = line.push(dot(size, tr(sv, en), i == self.width, Message::Width(i)));
                }
                if t == Tool::Text {
                    line = line.push(match &self.typing {
                        Some((_, s)) => Element::from(
                            text_input(tr("Skriv här", "Write here"), s)
                                .id(widget::Id::new(TEXT))
                                .on_input(Message::Typed)
                                .on_submit(|_| Message::TypedAll)
                                .width(240),
                        ),
                        None => say(tr("Tryck där texten ska stå", "Press where the text should be")),
                    });
                }
                line.into()
            }
            Tool::Hide => {
                let n = self.chosen().len();
                match (&self.words, self.looking) {
                    (Words::Reading, true) => line.push(say(tr("Letar…", "Looking…"))).into(),
                    (Words::Failed(e), true) => line.push(soft_one(e.as_str())).into(),
                    (Words::Found(_), true) | (Words::None, true) if !self.found.is_empty() => {
                        let hide = tr("Dölj det markerade", "Hide what is marked");
                        line.push(say(tr("Tryck på det som ska synas", "Press what should be seen")))
                            .push(press(hide, (n > 0).then_some(Message::HideFound)))
                            .into()
                    }
                    (Words::Found(_), true) => line
                        .push(say(tr("Hittade inget. Dra över det som ska döljas.", "Found nothing. Drag over what to hide.")))
                        .into(),
                    _ => line
                        .push(say(tr("Dra över det som ska döljas", "Drag over what to hide")))
                        .push(button::standard(tr("Hitta känsligt", "Find what is private")).on_press(Message::Read))
                        .into(),
                }
            }
            Tool::Read => match &self.words {
                Words::Reading | Words::None => line.push(say(tr("Läser…", "Reading…"))).into(),
                Words::Failed(e) => line.push(soft_one(e.as_str())).into(),
                Words::Found(w) if w.is_empty() => line.push(say(tr("Ingen text hittades", "Found no text"))).into(),
                Words::Found(_) => {
                    let picked = self.picked.is_some();
                    let label = match (self.copied, picked) {
                        (true, _) => tr("Kopierat", "Copied"),
                        (false, true) => tr("Kopiera det markerade", "Copy what is marked"),
                        (false, false) => tr("Kopiera all text", "Copy all text"),
                    };
                    line.push(say(tr("Dra över texten för att markera", "Drag over the text to mark it")))
                        .push(press(label, Some(Message::CopyWords)))
                        .into()
                }
            },
            _ => line.into(),
        }
    }
}

fn color(c: Rgb) -> Color {
    Color::from_rgb8(c[0], c[1], c[2])
}

fn ring_button<'a>(inside: Element<'a, Message>, label: &'static str, on: bool, press: Message) -> Element<'a, Message> {
    let style = move |t: &Theme, over: bool| {
        let c = t.cosmic();
        button::Style {
            border_radius: 14.0.into(),
            border_width: if on || over { 2.0 } else { 0.0 },
            border_color: if on { c.accent_color().into() } else { Color { a: 0.3, ..c.on_bg_color().into() } },
            ..button::Style::new()
        }
    };
    let b = button::custom(container(inside).center(Length::Fill))
        .width(28)
        .height(28)
        .padding(0)
        .class(theme::Button::Custom {
            active: Box::new(move |f, t| style(t, f)),
            disabled: Box::new(move |t| style(t, false)),
            hovered: Box::new(move |_, t| style(t, true)),
            pressed: Box::new(move |_, t| style(t, true)),
        })
        .on_press(press);
    widget::tooltip(b, widget::text::caption(label), widget::tooltip::Position::Top).into()
}

fn swatch<'a>(c: Rgb, label: &'static str, on: bool, press: Message) -> Element<'a, Message> {
    let fill = theme::Container::custom(move |t: &Theme| container::Style {
        background: Some(cosmic::iced::Background::Color(color(c))),
        border: cosmic::iced::Border {
            radius: 9.0.into(),
            width: 1.0,
            color: Color { a: 0.25, ..t.cosmic().on_bg_color().into() },
        },
        ..Default::default()
    });
    ring_button(container(space::horizontal().width(18).height(18)).class(fill).into(), label, on, press)
}

fn dot<'a>(size: f32, label: &'static str, on: bool, press: Message) -> Element<'a, Message> {
    let fill = theme::Container::custom(move |t: &Theme| container::Style {
        background: Some(cosmic::iced::Background::Color(t.cosmic().on_bg_color().into())),
        border: cosmic::iced::Border { radius: (size / 2.0).into(), ..Default::default() },
        ..Default::default()
    });
    ring_button(container(space::horizontal().width(size).height(size)).class(fill).into(), label, on, press)
}

// --- the picture itself -----------------------------------------------------------------

struct Sheet<'a>(&'a Editor);

impl canvas::Program<Message, Theme, Renderer> for Sheet<'_> {
    type State = ();

    fn draw(&self, (): &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let e = self.0;
        e.view.size.set(bounds.size());
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        if let Some((handle, to)) = e.view.seen(&e.now, e.opaque, e.version) {
            frame.draw_image(to, &handle);
        }
        vec![frame.into_geometry()]
    }
}

/// What is drawn over it while it is worked on, and what the pointer does.
struct Over<'a>(&'a Editor);

#[derive(Default)]
struct Pointer {
    down: bool,
    ctrl: bool,
    last: Option<(std::time::Instant, Point)>,
}

impl canvas::Program<Message, Theme, Renderer> for Over<'_> {
    type State = Pointer;

    fn update(&self, s: &mut Pointer, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        self.0.view.size.set(bounds.size());
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                s.ctrl = m.control();
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(b @ (mouse::Button::Left | mouse::Button::Middle))) => {
                let p = cursor.position_in(bounds)?;
                s.down = true;
                if *b == mouse::Button::Middle {
                    return Some(Action::publish(Message::Hold(p)).and_capture());
                }
                let now = std::time::Instant::now();
                let twice = s.last.is_some_and(|(t, was)| {
                    now.duration_since(t).as_millis() < 400 && was.distance(p) < 6.0
                });
                s.last = Some((now, p));
                if twice && self.0.tool == Tool::Look {
                    s.last = None;
                    return Some(Action::publish(Message::Twice(p)).and_capture());
                }
                Some(Action::publish(Message::Down(p)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if s.down => {
                // Outside too, while the button is held.
                let p = cursor.position()?;
                Some(Action::publish(Message::Move(Point::new(p.x - bounds.x, p.y - bounds.y))).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left | mouse::Button::Middle)) if s.down => {
                s.down = false;
                Some(Action::publish(Message::Up).and_capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let p = cursor.position_in(bounds)?;
                Some(Action::publish(Message::Scroll(*delta, p, s.ctrl)).and_capture())
            }
            _ => None,
        }
    }

    fn mouse_interaction(&self, _: &Pointer, bounds: Rectangle, cursor: mouse::Cursor) -> Interaction {
        let e = self.0;
        if let Grip::Holding(_) = e.grip {
            return Interaction::Grabbing;
        }
        let Some(p) = cursor.position_in(bounds) else { return Interaction::None };
        match e.tool {
            Tool::Look if e.view.is_cut(e.size()) => Interaction::Grab,
            Tool::Look => Interaction::None,
            Tool::Read => match e.words {
                Words::Found(_) => Interaction::Text,
                _ => Interaction::Progress,
            },
            Tool::Text => Interaction::Text,
            Tool::Crop => {
                let edges = match e.grip {
                    Grip::Edges(l, t, r, b) => Some((l, t, r, b)),
                    _ => e.edges(p),
                };
                match edges {
                    Some((true, true, ..) | (_, _, true, true)) => Interaction::ResizingDiagonallyDown,
                    Some((true, _, _, true) | (_, true, true, _)) => Interaction::ResizingDiagonallyUp,
                    Some((true, ..) | (_, _, true, _)) => Interaction::ResizingHorizontally,
                    Some(_) => Interaction::ResizingVertically,
                    None if !e.is_whole() && e.crop_part().is_some_and(|c| c.holds(e.place().in_picture(p))) => {
                        Interaction::Move
                    }
                    None => Interaction::Crosshair,
                }
            }
            Tool::Hide if e.found.iter().any(|f| f.holds(e.place().in_picture(p))) => Interaction::Pointer,
            _ => Interaction::Crosshair,
        }
    }

    fn draw(&self, _: &Pointer, renderer: &Renderer, theme: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let e = self.0;
        // Through a cache, new each time, so that all of it is painted again:
        // iced's software renderer works out what has changed from the paths
        // without their width, and would leave pieces of lines behind.
        let geometry = canvas::Cache::new().draw(renderer, bounds.size(), |frame| {
            let place = e.view.place(e.size());
            let accent: Color = theme.cosmic().accent_color().into();
            let boxed = |p: &Part| {
                let a = place.on_screen(At::new(p.x as f32, p.y as f32));
                Rectangle::new(a, Size::new(p.w as f32 * place.k, p.h as f32 * place.k))
            };
            if let Words::Found(words) = &e.words
                && e.tool == Tool::Read
            {
                let picked = e.picked.map(|(a, b)| a.min(b)..=a.max(b));
                for (i, w) in words.iter().enumerate() {
                    let r = boxed(&w.part);
                    if picked.as_ref().is_some_and(|p| p.contains(&i)) {
                        // To the next word on the line, as when marking text elsewhere.
                        let wide = match words.get(i + 1) {
                            Some(n) if n.line == w.line && picked.as_ref().is_some_and(|p| p.contains(&(i + 1))) => {
                                boxed(&n.part).x - r.x
                            }
                            _ => r.width,
                        };
                        let r = Rectangle::new(r.position() - Vector::new(0.0, 2.0), Size::new(wide.max(1.0), r.height + 4.0));
                        frame.fill_rectangle(r.position(), r.size(), Color { a: 0.45, ..accent });
                    } else {
                        let y = r.y + r.height + 2.0;
                        frame.stroke(
                            &Path::line(Point::new(r.x, y), Point::new(r.x + r.width, y)),
                            Stroke::default().with_width(1.5).with_color(Color { a: 0.8, ..accent }),
                        );
                    }
                }
            }
            for (i, p) in e.found.iter().enumerate() {
                let r = boxed(p);
                let off = e.not.contains(&i);
                if !off {
                    frame.fill_rectangle(r.position(), r.size(), Color { a: 0.75, ..Color::BLACK });
                }
                let dash = [4.0, 4.0];
                let mut line = Stroke::default().with_width(2.0).with_color(accent);
                if off {
                    line.line_dash = LineDash { segments: &dash, offset: 0 };
                }
                frame.stroke(&Path::rectangle(r.position(), r.size()), line);
            }
            if let Grip::Hiding(a, b) = e.grip
                && let Some(p) = Part::between(a, b, e.size())
            {
                let r = boxed(&p);
                frame.fill_rectangle(r.position(), r.size(), Color::BLACK);
            }
            if e.tool == Tool::Crop {
                e.draw_crop(frame, &place, bounds.size());
            }
            if let Some(shape) = &e.shape {
                e.draw_shape(frame, shape, &place);
            }
            if let Some((at, s)) = &e.typing {
                let size = letters(e.line()) * place.k;
                let to = place.on_screen(*at);
                let empty = s.is_empty();
                let mut ink = color(e.ink());
                if empty {
                    ink.a = 0.5;
                }
                frame.fill_text(canvas::Text {
                    content: if empty { "Aa".into() } else { s.clone() },
                    position: to,
                    color: ink,
                    size: size.into(),
                    line_height: crate::letters::LINE.into(),
                    font: cosmic::font::semibold(),
                    ..Default::default()
                });
                let y = to.y + size * crate::letters::LINE + 2.0;
                frame.stroke(
                    &Path::line(Point::new(to.x, y), Point::new(to.x + size * 1.5, y)),
                    Stroke::default().with_width(2.0).with_color(accent),
                );
            }
        });
        vec![geometry]
    }
}

impl Editor {
    fn draw_crop(&self, frame: &mut canvas::Frame, place: &Place, room: Size) {
        let (a, b) = (place.on_screen(self.crop.0), place.on_screen(self.crop.1));
        let dark = Color { a: 0.55, ..Color::BLACK };
        // Only over the picture, not over the window around it.
        let (w, h) = self.size();
        let end = place.on_screen(At::new(w as f32, h as f32));
        let (left, top) = (place.at.x.max(0.0), place.at.y.max(0.0));
        let (right, bottom) = (end.x.min(room.width), end.y.min(room.height));
        let mut shade = |x0: f32, y0: f32, x1: f32, y1: f32| {
            if x1 > x0 && y1 > y0 {
                frame.fill_rectangle(Point::new(x0, y0), Size::new(x1 - x0, y1 - y0), dark);
            }
        };
        shade(left, top, right, a.y);
        shade(left, b.y, right, bottom);
        shade(left, a.y.max(top), a.x, b.y.min(bottom));
        shade(b.x, a.y.max(top), right, b.y.min(bottom));
        let size = Size::new(b.x - a.x, b.y - a.y);
        let line = |alpha: f32, width: f32| Stroke::default().with_width(width).with_color(Color { a: alpha, ..Color::WHITE });
        if self.grip != Grip::Nothing {
            for i in [1.0, 2.0] {
                let (x, y) = (a.x + size.width * i / 3.0, a.y + size.height * i / 3.0);
                frame.stroke(&Path::line(Point::new(x, a.y), Point::new(x, b.y)), line(0.4, 1.0));
                frame.stroke(&Path::line(Point::new(a.x, y), Point::new(b.x, y)), line(0.4, 1.0));
            }
        }
        // Dark around the white, so that it is seen on every picture.
        let edge = Color { a: 0.35, ..Color::BLACK };
        frame.stroke(&Path::rectangle(a, size), Stroke::default().with_width(3.5).with_color(edge));
        frame.stroke(&Path::rectangle(a, size), line(0.9, 1.5));
        // The corners and the middles, where it can be held.
        let long = 18.0_f32.min(size.width / 3.0).min(size.height / 3.0).max(4.0);
        let middle = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let mut held = Vec::new();
        for (x, sx) in [(a.x, 1.0), (b.x, -1.0)] {
            for (y, sy) in [(a.y, 1.0), (b.y, -1.0)] {
                held.push(Path::new(|p| {
                    p.move_to(Point::new(x + sx * long, y));
                    p.line_to(Point::new(x, y));
                    p.line_to(Point::new(x, y + sy * long));
                }));
            }
            held.push(Path::line(Point::new(x, middle.y - long / 2.0), Point::new(x, middle.y + long / 2.0)));
        }
        for y in [a.y, b.y] {
            held.push(Path::line(Point::new(middle.x - long / 2.0, y), Point::new(middle.x + long / 2.0, y)));
        }
        let round = |s: Stroke<'static>| Stroke { line_cap: LineCap::Round, line_join: LineJoin::Round, ..s };
        for p in &held {
            frame.stroke(p, round(Stroke::default().with_width(6.5).with_color(edge)));
        }
        for p in &held {
            frame.stroke(p, round(line(1.0, 4.0)));
        }
    }

    /// The same as `ops::draw`, on the screen.
    fn draw_shape(&self, frame: &mut canvas::Frame, shape: &Shape, place: &Place) {
        let at = |p: At| place.on_screen(p);
        let width = self.line();
        let ink = color(self.ink());
        let stroke = |w: f32, c: Color| Stroke {
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default().with_width(w * place.k).with_color(c)
        };
        match shape {
            Shape::Pen(points) | Shape::Marker(points) => {
                let path = Path::new(|p| {
                    bend(points, |b| match b {
                        Bend::Start(a) => p.move_to(at(a)),
                        Bend::Line(a) => p.line_to(at(a)),
                        Bend::Curve(c, a) => p.quadratic_curve_to(at(c), at(a)),
                    });
                });
                if matches!(shape, Shape::Marker(_)) {
                    frame.stroke(&path, stroke(marker(width), Color { a: 0.5, ..ink }));
                } else {
                    frame.stroke(&path, stroke(width, ink));
                }
            }
            Shape::Arrow(a, b) => {
                let (end, head) = arrow(*a, *b, width);
                frame.stroke(&Path::line(at(*a), at(end)), stroke(width, ink));
                let head = Path::new(|p| {
                    p.move_to(at(head[0]));
                    p.line_to(at(head[1]));
                    p.line_to(at(head[2]));
                    p.close();
                });
                frame.fill(&head, Fill::from(ink));
            }
            Shape::Frame(a, b) | Shape::Ring(a, b) => {
                let (a, b) = (at(*a), at(*b));
                let corner = Point::new(a.x.min(b.x), a.y.min(b.y));
                let size = Size::new((a.x - b.x).abs(), (a.y - b.y).abs());
                if size.width < 0.5 || size.height < 0.5 {
                    return;
                }
                let path = if matches!(shape, Shape::Frame(..)) {
                    Path::rectangle(corner, size)
                } else {
                    Path::new(|p| {
                        p.ellipse(canvas::path::arc::Elliptical {
                            center: corner + Vector::new(size.width / 2.0, size.height / 2.0),
                            radii: Vector::new(size.width / 2.0, size.height / 2.0),
                            rotation: cosmic::iced::Radians(0.0),
                            start_angle: cosmic::iced::Radians(0.0),
                            end_angle: cosmic::iced::Radians(std::f32::consts::TAU),
                        });
                    })
                };
                frame.stroke(&path, stroke(width, ink));
            }
            Shape::Text(..) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn editor(w: u32, h: u32) -> Editor {
        let mut im = RgbaImage::from_pixel(w, h, Rgba([255; 4]));
        im.put_pixel(0, 0, Rgba([1, 2, 3, 255]));
        let e = Editor::new(Picture::new(im, "PNG"));
        // One of the screen's pixels for each of the picture's.
        e.view.size.set(Size::new(w as f32, h as f32));
        e
    }

    fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
        let _ = e.update(Message::Down(Point::new(from.0, from.1)));
        let _ = e.update(Message::Move(Point::new((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0)));
        let _ = e.update(Message::Move(Point::new(to.0, to.1)));
        let _ = e.update(Message::Up);
    }

    #[test]
    fn cutting() {
        let mut e = editor(400, 300);
        let _ = e.update(Message::Tool(Tool::Crop));
        assert!(e.is_whole());
        drag(&mut e, (100.0, 100.0), (300.0, 200.0));
        assert_eq!(e.crop_part(), Some(Part { x: 100, y: 100, w: 200, h: 100 }));
        // It is moved, and stays in the picture; then one corner is pulled.
        drag(&mut e, (200.0, 150.0), (900.0, 150.0));
        assert_eq!(e.crop_part(), Some(Part { x: 200, y: 100, w: 200, h: 100 }));
        drag(&mut e, (200.0, 100.0), (250.0, 120.0));
        assert_eq!(e.crop_part(), Some(Part { x: 250, y: 120, w: 150, h: 80 }));
        let _ = e.update(Message::Crop);
        assert_eq!(e.size(), (150, 80));
        assert!(e.changed());
        let _ = e.update(Message::Undo);
        assert_eq!(e.size(), (400, 300));
        assert!(!e.changed());
        let _ = e.update(Message::Redo);
        assert_eq!(e.size(), (150, 80));
    }

    #[test]
    fn proportions() {
        let mut e = editor(400, 300);
        let _ = e.update(Message::Tool(Tool::Crop));
        let _ = e.update(Message::Ratio(Some((1, 1))));
        assert_eq!(e.crop_part(), Some(Part { x: 50, y: 0, w: 300, h: 300 }));
        drag(&mut e, (350.0, 300.0), (250.0, 100.0));
        assert_eq!(e.crop_part(), Some(Part { x: 50, y: 0, w: 200, h: 200 }));
        drag(&mut e, (380.0, 280.0), (200.0, 270.0));
        let p = e.crop_part().unwrap();
        assert_eq!(p.w, p.h);
        assert_eq!((p.x + p.w, p.y + p.h), (380, 280));
    }

    #[test]
    fn drawing_and_going_back() {
        let mut e = editor(400, 300);
        let first = e.image().as_raw().clone();
        for t in [Tool::Pen, Tool::Marker, Tool::Arrow, Tool::Frame, Tool::Ring] {
            let _ = e.update(Message::Tool(t));
            drag(&mut e, (50.0, 50.0), (200.0, 150.0));
        }
        let _ = e.update(Message::Do(Op::Turn(1)));
        assert_eq!(e.done.len(), 6);
        assert_eq!(e.size(), (300, 400));
        for _ in 0..9 {
            let _ = e.update(Message::Undo);
        }
        assert_eq!(e.image().as_raw(), &first);
        assert!(!e.changed() && !e.can_undo() && e.can_redo());
        // A press without moving is a dot with the pen and nothing with the arrow.
        let _ = e.update(Message::Tool(Tool::Arrow));
        drag(&mut e, (50.0, 50.0), (50.0, 50.0));
        assert!(!e.changed());
        let _ = e.update(Message::Tool(Tool::Pen));
        drag(&mut e, (50.0, 50.0), (50.0, 50.0));
        assert!(e.changed());
    }

    #[test]
    fn what_was_saved() {
        let mut e = editor(40, 30);
        let _ = e.update(Message::Do(Op::Mirror));
        e.was_saved();
        assert!(!e.changed());
        let _ = e.update(Message::Undo);
        assert!(e.changed());
        let _ = e.update(Message::Do(Op::Flip));
        // As many changes as when it was saved, but not the same ones.
        assert!(e.changed());
    }

    #[test]
    fn what_is_marked_is_hidden_when_it_is_saved() {
        let mut e = editor(400, 300);
        e.first.exif = Some(Arc::new(vec![1]));
        assert!(e.exif().is_some());
        let _ = e.update(Message::Tool(Tool::Hide));
        let _ = e.update(Message::Read);
        let word = |text: &str, x| Word { text: text.into(), part: Part { x, y: 50, w: 60, h: 12 }, line: 0, block: 0 };
        let words = vec![word("Mejla", 10), word("anna@example.org", 80), word("eller", 160), word("bo@example.org", 230)];
        let _ = e.update(Message::Words(e.version, Ok(words)));
        assert_eq!(e.chosen().len(), 2);
        // The second should be seen after all.
        let _ = e.update(Message::Down(Point::new(240.0, 55.0)));
        let _ = e.update(Message::Up);
        // Something else is hidden by hand, and the marks stay.
        drag(&mut e, (300.0, 200.0), (350.0, 250.0));
        assert_eq!(e.chosen().len(), 1);
        let im = e.finish();
        assert_eq!(im.get_pixel(100, 55).0, [0, 0, 0, 255]);
        assert_eq!(im.get_pixel(240, 55).0, [255; 4]);
        assert_eq!(im.get_pixel(320, 220).0, [0, 0, 0, 255]);
        assert!(e.exif().is_none());
    }

    #[test]
    fn writing() {
        let mut e = editor(400, 300);
        let _ = e.update(Message::Tool(Tool::Text));
        let _ = e.update(Message::Down(Point::new(100.0, 100.0)));
        let _ = e.update(Message::Typed("Hej".into()));
        assert!(e.changed());
        // Escape first takes away what is written, and then the tool.
        let _ = e.update(Message::Leave);
        assert!(!e.changed() && e.tool == Tool::Text);
        let _ = e.update(Message::Down(Point::new(100.0, 100.0)));
        let _ = e.update(Message::Typed("Hej".into()));
        assert!(e.finish().pixels().any(|p| p.0[0] > 200 && p.0[1] < 90));
    }

    #[test]
    fn old_words_are_not_believed() {
        let mut e = editor(400, 300);
        let _ = e.update(Message::Tool(Tool::Read));
        let old = e.version;
        let _ = e.update(Message::Tool(Tool::Look));
        let _ = e.update(Message::Do(Op::Turn(1)));
        let _ = e.update(Message::Words(old, Ok(Vec::new())));
        assert!(!matches!(e.words, Words::Found(_)));
    }
}
