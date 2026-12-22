//! Choosing what the picture should show. The screens stand still while one
//! chooses: what is seen is the picture that was already taken.

use std::sync::Mutex;

use ai_picture::scale::{self, How};
use ai_shared::{
    files,
    style::{self, GAP, chip, named, one, tool},
    words::tr,
    work,
};
use cosmic::{
    Element, Renderer, Task, Theme, app,
    iced::{
        Alignment, Color, Event, Length, Limits, Point, Rectangle, Size, Subscription, event,
        core::{event::wayland::OutputEvent, image::Handle},
        keyboard::{self, Key, key::Named},
        mouse::{self, Interaction},
        platform_specific::shell::commands::layer_surface::{
            Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, get_layer_surface,
        },
        runtime::platform_specific::wayland::layer_surface::{IcedOutput, SctkLayerSurfaceSettings},
        widget::{
            canvas::{self, Action, Geometry, Path, Stroke},
            column, row, stack,
        },
        window,
    },
    theme,
    widget::{self, container, space, text},
};
use image::{RgbaImage, imageops};
use serde::{Deserialize, Serialize};
use wayland_client::protocol::wl_output::WlOutput;

use crate::capture::{Camera, Screen, Window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Area,
    Screen,
    Window,
}

/// What happens to the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Then {
    #[default]
    Edit,
    Copy,
    Save,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub then: Then,
}

impl Settings {
    fn file() -> std::path::PathBuf {
        files::config_dir().join("ai-screenshot/settings.json")
    }

    pub fn load() -> Self {
        files::load(&Self::file())
    }
}

/// What was chosen, for `run` when the windows are gone.
static CHOSEN: Mutex<(Option<RgbaImage>, Then)> = Mutex::new((None, Then::Edit));

pub fn run(screens: Vec<Screen>, mode: Mode, then: Option<Then>) -> (Option<RgbaImage>, Then) {
    let settings = cosmic::app::Settings::default().no_main_window(true).exit_on_close(false);
    if let Err(e) = cosmic::app::run::<Choose>(settings, (screens, mode, then)) {
        eprintln!("ai-screenshot: {e}");
    }
    CHOSEN.lock().map(|mut c| (c.0.take(), c.1)).unwrap_or_default()
}

// The large one comes once for every screen.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum Message {
    Output(OutputEvent, WlOutput),
    Down(window::Id, Point),
    Move(Point),
    Up,
    Key(Key),
    Mode(Mode),
    Then(Then),
    Windows(Vec<(Window, Handle)>),
    Window(usize),
    Leave,
}

struct Surface {
    id: window::Id,
    output: WlOutput,
    screen: usize,
    size: Size,
}

pub struct Choose {
    core: app::Core,
    screens: Vec<(Screen, Handle)>,
    surfaces: Vec<Surface>,
    mode: Mode,
    then: Then,
    /// Said on the command line, so it is not remembered.
    told: bool,
    /// On which surface, from where and to where.
    drag: Option<(window::Id, Point, Point)>,
    windows: Option<Vec<(Window, Handle)>>,
}

fn between(a: Point, b: Point) -> Rectangle {
    Rectangle::new(Point::new(a.x.min(b.x), a.y.min(b.y)), Size::new((a.x - b.x).abs(), (a.y - b.y).abs()))
}

/// The part of the screen's picture that was marked on a surface of this size.
fn part(image: &RgbaImage, marked: Rectangle, on: Size) -> (u32, u32, u32, u32) {
    let (w, h) = image.dimensions();
    let (kx, ky) = (w as f32 / on.width.max(1.0), h as f32 / on.height.max(1.0));
    let x = |v: f32| (v * kx).round().clamp(0.0, w as f32) as u32;
    let y = |v: f32| (v * ky).round().clamp(0.0, h as f32) as u32;
    let (x0, y0) = (x(marked.x), y(marked.y));
    (x0, y0, x(marked.x + marked.width) - x0, y(marked.y + marked.height) - y0)
}

impl Choose {
    fn done(&self, image: Option<RgbaImage>) -> app::Task<Message> {
        if let Ok(mut c) = CHOSEN.lock() {
            *c = (image, self.then);
        }
        if !self.told {
            let _ = files::save(&Settings::file(), &Settings { then: self.then });
        }
        let gone = self.surfaces.iter().map(|s| destroy_layer_surface(s.id));
        Task::batch(gone).chain(cosmic::iced::exit())
    }

    fn surface(&self, id: window::Id) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.id == id)
    }

    fn output(&mut self, event: OutputEvent, output: WlOutput) -> app::Task<Message> {
        match event {
            OutputEvent::Created(Some(info)) | OutputEvent::InfoUpdate(info) => {
                if self.surfaces.iter().any(|s| s.output == output) {
                    return Task::none();
                }
                let (Some(name), Some((w, h))) = (info.name, info.logical_size) else { return Task::none() };
                let Some(screen) = self.screens.iter().position(|(s, _)| s.name == name) else { return Task::none() };
                let id = window::Id::unique();
                self.surfaces.push(Surface { id, output: output.clone(), screen, size: Size::new(w as f32, h as f32) });
                get_layer_surface(SctkLayerSurfaceSettings {
                    id,
                    layer: Layer::Overlay,
                    keyboard_interactivity: KeyboardInteractivity::Exclusive,
                    anchor: Anchor::all(),
                    output: IcedOutput::Output(output),
                    namespace: "ai-screenshot".into(),
                    size: Some((None, None)),
                    exclusive_zone: -1,
                    size_limits: Limits::NONE.min_height(1.0).min_width(1.0),
                    ..Default::default()
                })
            }
            OutputEvent::Removed => {
                let gone: Vec<_> = self.surfaces.extract_if(.., |s| s.output == output).collect();
                Task::batch(gone.into_iter().map(|s| destroy_layer_surface(s.id)))
            }
            OutputEvent::Created(None) => Task::none(),
        }
    }

    /// The windows' pictures, small enough to show many of them.
    fn find_windows(&self) -> app::Task<Message> {
        if self.windows.is_some() {
            return Task::none();
        }
        work::app(
            || {
                let all = Camera::open().map(|mut c| c.windows()).unwrap_or_default();
                all.into_iter()
                    .map(|w| {
                        let small = scale::within(&w.image, (560, 360), How::Fine);
                        let handle = Handle::from_rgba(small.width(), small.height(), small.into_raw());
                        (w, handle)
                    })
                    .collect()
            },
            Message::Windows,
        )
    }

    fn bar(&self) -> Element<'_, Message> {
        let modes = [
            (Mode::Area, tr("Område", "Area")),
            (Mode::Screen, tr("Hela skärmen", "Whole screen")),
            (Mode::Window, tr("Fönster", "Window")),
        ];
        let thens = [
            (Then::Edit, tr("Redigera", "Edit")),
            (Then::Copy, tr("Kopiera", "Copy")),
            (Then::Save, tr("Spara", "Save")),
        ];
        let line = || {
            container(space::vertical().height(22))
                .width(1)
                .class(theme::Container::custom(|t: &Theme| container::Style {
                    background: Some(cosmic::iced::Background::Color(Color { a: 0.25, ..t.cosmic().on_bg_color().into() })),
                    ..Default::default()
                }))
        };
        let mut bar = row![].spacing(6).align_y(Alignment::Center);
        for (m, label) in modes {
            bar = bar.push(chip(label, m == self.mode, Message::Mode(m)));
        }
        bar = bar.push(line()).push(style::soft(tr("och sedan", "and then")));
        for (t, label) in thens {
            bar = bar.push(chip(label, t == self.then, Message::Then(t)));
        }
        bar = bar.push(line());
        bar = bar.push(tool(named("window-close-symbolic", 16), 32.0, tr("Avbryt (Esc)", "Cancel (Esc)"), false, Some(Message::Leave)));
        container(bar)
            .padding([8, 12])
            .class(theme::Container::custom(|t: &Theme| {
                let c = t.cosmic();
                container::Style {
                    background: Some(cosmic::iced::Background::Color(c.background(false).base.into())),
                    text_color: Some(c.on_bg_color().into()),
                    icon_color: Some(c.on_bg_color().into()),
                    border: cosmic::iced::Border {
                        radius: 24.0.into(),
                        width: 1.0,
                        color: Color { a: 0.2, ..c.on_bg_color().into() },
                    },
                    ..Default::default()
                }
            }))
            .into()
    }

    fn window_list(&self, size: Size) -> Element<'_, Message> {
        let Some(windows) = &self.windows else {
            return container(on_dark(tr("Hämtar fönstren…", "Getting the windows…"))).center(Length::Fill).into();
        };
        if windows.is_empty() {
            return container(on_dark(tr("Inga fönster är öppna", "No windows are open"))).center(Length::Fill).into();
        }
        let cards = windows
            .iter()
            .enumerate()
            .map(|(i, (w, handle))| {
                let title = if w.title.is_empty() { &w.app } else { &w.title };
                let picture = widget::image(handle.clone()).content_fit(cosmic::iced::ContentFit::ScaleDown);
                let inside = column![
                    container(picture).center_x(Length::Fill).center_y(190),
                    one(text::body(title.as_str())),
                ]
                .spacing(8)
                .align_x(Alignment::Center);
                style::card_button(inside, 12, Length::Shrink, false, Message::Window(i))
            })
            .collect::<Vec<_>>();
        let columns = ((size.width - 80.0) / 310.0).clamp(1.0, 4.0) as usize;
        let columns = columns.min(windows.len());
        let grid = container(style::grid(cards, columns, GAP)).max_width(columns as f32 * 330.0);
        widget::scrollable(container(grid).center_x(Length::Fill).padding([48, 40, 110, 40])).height(Length::Fill).into()
    }
}

/// On the darkened screen, whatever the theme is.
fn on_dark<'a>(s: &'a str) -> Element<'a, Message> {
    text::title4(s)
        .class(theme::Text::Color(Color::WHITE))
        .into()
}

impl cosmic::Application for Choose {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = (Vec<Screen>, Mode, Option<Then>);
    type Message = Message;
    const APP_ID: &'static str = "lfs.ainative.Screenshot";

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(core: app::Core, (screens, mode, then): Self::Flags) -> (Self, app::Task<Message>) {
        let screens = screens
            .into_iter()
            .map(|s| {
                let handle = Handle::from_rgba(s.image.width(), s.image.height(), s.image.as_raw().clone());
                (s, handle)
            })
            .collect();
        let app = Self {
            core,
            screens,
            surfaces: Vec::new(),
            mode,
            told: then.is_some(),
            then: then.unwrap_or_else(|| Settings::load().then),
            drag: None,
            windows: None,
        };
        let windows = if mode == Mode::Window { app.find_windows() } else { Task::none() };
        (app, windows)
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|event, _, _| match event {
            Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => Some(Message::Key(key)),
            Event::PlatformSpecific(event::PlatformSpecific::Wayland(event::wayland::Event::Output(e, o))) => {
                Some(Message::Output(e, o))
            }
            _ => None,
        })
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        match message {
            Message::Output(e, o) => return self.output(e, o),
            Message::Down(id, p) => match self.mode {
                Mode::Area => self.drag = Some((id, p, p)),
                Mode::Screen => {
                    if let Some(s) = self.surface(id) {
                        let image = self.screens[s.screen].0.image.clone();
                        return self.done(Some(image));
                    }
                }
                Mode::Window => {}
            },
            Message::Move(p) => {
                if let Some((_, _, to)) = &mut self.drag {
                    *to = p;
                }
            }
            Message::Up => {
                let Some((id, a, b)) = self.drag.take() else { return Task::none() };
                let marked = between(a, b);
                // A press without moving is a slip.
                if marked.width < 4.0 || marked.height < 4.0 {
                    return Task::none();
                }
                let Some(s) = self.surface(id) else { return Task::none() };
                let image = &self.screens[s.screen].0.image;
                let (x, y, w, h) = part(image, marked, s.size);
                if w > 0 && h > 0 {
                    let cut = imageops::crop_imm(image, x, y, w, h).to_image();
                    return self.done(Some(cut));
                }
            }
            Message::Key(Key::Named(Named::Escape)) => {
                if self.drag.take().is_none() {
                    return self.done(None);
                }
            }
            Message::Key(Key::Named(Named::Enter)) if self.mode != Mode::Window => {
                // The one that has the keyboard, or the only one.
                let id = self.core.focused_window();
                let s = self.surfaces.iter().find(|s| Some(s.id) == id).or(self.surfaces.first());
                if let Some(s) = s {
                    let image = self.screens[s.screen].0.image.clone();
                    return self.done(Some(image));
                }
            }
            Message::Key(_) => {}
            Message::Mode(m) => {
                self.mode = m;
                self.drag = None;
                if m == Mode::Window {
                    return self.find_windows();
                }
            }
            Message::Then(t) => {
                self.then = t;
                self.told = false;
            }
            Message::Windows(w) => self.windows = Some(w),
            Message::Window(i) => {
                let image = self.windows.as_ref().and_then(|w| w.get(i)).map(|(w, _)| w.image.clone());
                return self.done(image);
            }
            Message::Leave => return self.done(None),
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        space::horizontal().into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        let Some(s) = self.surface(id) else { return space::horizontal().into() };
        let back = widget::canvas(Still(&self.screens[s.screen].1)).width(Length::Fill).height(Length::Fill);
        let over = widget::canvas(Over { app: self, on: s }).width(Length::Fill).height(Length::Fill);
        let mut all = stack![back, over];
        if self.mode == Mode::Window {
            all = all.push(self.window_list(s.size));
        }
        if self.drag.is_none() {
            all = all.push(
                container(self.bar()).width(Length::Fill).height(Length::Fill).padding(32)
                    .align_x(Alignment::Center).align_y(Alignment::End),
            );
        }
        all.into()
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        Some(cosmic::iced::theme::Style {
            background_color: Color::BLACK,
            text_color: Color::WHITE,
            icon_color: Color::WHITE,
        })
    }
}

/// The screen as it was.
struct Still<'a>(&'a Handle);

impl canvas::Program<Message, Theme, Renderer> for Still<'_> {
    type State = ();

    fn draw(&self, (): &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.draw_image(Rectangle::with_size(bounds.size()), self.0);
        vec![frame.into_geometry()]
    }
}

struct Over<'a> {
    app: &'a Choose,
    on: &'a Surface,
}

impl canvas::Program<Message, Theme, Renderer> for Over<'_> {
    type State = bool;

    fn update(&self, down: &mut bool, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Message>> {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                *down = true;
                Some(Action::publish(Message::Down(self.on.id, p)).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if *down => {
                let p = cursor.position()?;
                let p = Point::new(p.x.clamp(0.0, bounds.width), p.y.clamp(0.0, bounds.height));
                Some(Action::publish(Message::Move(p)))
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *down => {
                *down = false;
                Some(Action::publish(Message::Up).and_capture())
            }
            _ => None,
        }
    }

    fn mouse_interaction(&self, _: &bool, _: Rectangle, _: mouse::Cursor) -> Interaction {
        match self.app.mode {
            Mode::Area => Interaction::Crosshair,
            Mode::Screen => Interaction::Pointer,
            Mode::Window => Interaction::None,
        }
    }

    fn draw(&self, _: &bool, renderer: &Renderer, theme: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let all = bounds.size();
        let geometry = canvas::Cache::new().draw(renderer, all, |frame| {
            let shade = |alpha: f32| Color { a: alpha, ..Color::BLACK };
            let accent: Color = theme.cosmic().accent_color().into();
            let marked = self.app.drag.filter(|(id, ..)| *id == self.on.id).map(|(_, a, b)| between(a, b));
            let Some(m) = marked else {
                let alpha = match self.app.mode {
                    Mode::Area => 0.3,
                    Mode::Screen => 0.12,
                    Mode::Window => 0.72,
                };
                frame.fill_rectangle(Point::ORIGIN, all, shade(alpha));
                return;
            };
            // Four parts around it, so that what is marked is seen as it is.
            let (right, bottom) = (m.x + m.width, m.y + m.height);
            for (x, y, w, h) in [
                (0.0, 0.0, all.width, m.y),
                (0.0, bottom, all.width, all.height - bottom),
                (0.0, m.y, m.x, m.height),
                (right, m.y, all.width - right, m.height),
            ] {
                if w > 0.0 && h > 0.0 {
                    frame.fill_rectangle(Point::new(x, y), Size::new(w, h), shade(0.45));
                }
            }
            if m.width < 1.0 || m.height < 1.0 {
                return;
            }
            frame.stroke(&Path::rectangle(m.position(), m.size()), Stroke::default().with_width(2.0).with_color(accent));
            let (_, _, w, h) = part(&self.app.screens[self.on.screen].0.image, m, self.on.size);
            let label = format!("{w} × {h}");
            let wide = label.chars().count() as f32 * 8.0 + 16.0;
            // Below it, or inside when there is no room.
            let y = if bottom + 34.0 < all.height { bottom + 8.0 } else { (bottom - 34.0).max(4.0) };
            let x = (right - wide).max(4.0);
            frame.fill(&Path::rounded_rectangle(Point::new(x, y), Size::new(wide, 26.0), 8.0.into()), shade(0.8));
            frame.fill_text(canvas::Text {
                content: label,
                position: Point::new(x + wide / 2.0, y + 13.0),
                color: Color::WHITE,
                size: 14.0.into(),
                align_x: cosmic::iced::core::text::Alignment::Center,
                align_y: cosmic::iced::alignment::Vertical::Center,
                font: cosmic::font::default(),
                ..Default::default()
            });
        });
        vec![geometry]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_that_is_marked() {
        // A screen with 1.5 times as many pixels as it says.
        let im = RgbaImage::new(2880, 1800);
        let on = Size::new(1920.0, 1200.0);
        let m = between(Point::new(110.0, 220.0), Point::new(10.0, 20.0));
        assert_eq!(part(&im, m, on), (15, 30, 150, 300));
        let all = between(Point::ORIGIN, Point::new(1920.0, 1200.0));
        assert_eq!(part(&im, all, on), (0, 0, 2880, 1800));
        let over = between(Point::new(1900.0, 1190.0), Point::new(2000.0, 1300.0));
        assert_eq!(part(&im, over, on), (2850, 1785, 30, 15));
    }
}
