//! The window: a field to search in and what has been copied, the newest
//! first. It lies above the other windows, as the launcher does, and goes
//! away when something has been chosen.

use std::{fs, path::PathBuf, time::{Duration, SystemTime}};

use ai_shared::{
    files, outside,
    style::{self, GAP, chip, colored, hollow, line_button, named, notice, one, soft, soft_one, tool},
    words::{ago, fold, found, many, size, tr},
    work,
};
use cosmic::{
    Element, Task, Theme, app,
    iced::{
        Alignment, Background, Border, Color, ContentFit, Event, Length, Limits, Subscription, event,
        event::{PlatformSpecific, wayland},
        keyboard::{self, Key, key::Named},
        platform_specific::shell::commands::layer_surface::{
            Anchor, KeyboardInteractivity, Layer, destroy_layer_surface, get_layer_surface,
        },
        runtime::platform_specific::wayland::layer_surface::SctkLayerSurfaceSettings,
        widget::{column, row, scrollable},
        window,
    },
    theme,
    widget::{self, button, container, mouse_area, space, text, text_input, toggler},
};

use crate::{
    store::{self, Entry, Settings, What, path},
    watch::{self, Ask},
};

const FIELD: &str = "search";
const LIST: &str = "list";
const WIDE: f32 = 640.0;
const HIGH: f32 = 580.0;
/// Every line is as high, so that the chosen one is easy to scroll to.
const LINE: f32 = 64.0;
/// So many are shown at once; the rest are found by searching.
const SHOWN: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    All,
    Text,
    Pictures,
    Files,
    Pinned,
}

impl Kind {
    const ALL: [Self; 5] = [Self::All, Self::Text, Self::Pictures, Self::Files, Self::Pinned];

    fn name(self) -> &'static str {
        match self {
            Self::All => tr("Allt", "Everything"),
            Self::Text => tr("Text", "Text"),
            Self::Pictures => tr("Bilder", "Pictures"),
            Self::Files => tr("Filer", "Files"),
            Self::Pinned => tr("Fästa", "Pinned"),
        }
    }

    fn has(self, e: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Text => matches!(e.what, What::Text(_)),
            Self::Pictures => matches!(e.what, What::Picture { .. }),
            Self::Files => matches!(e.what, What::Files(_)),
            Self::Pinned => e.pinned,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Ready,
    Search(String),
    Kind(Kind),
    Step(isize),
    Use(u64),
    UseChosen,
    Copied(Result<(), String>),
    Remove(u64),
    RemoveChosen,
    Pin(u64),
    PinChosen,
    Clear,
    Keep(bool),
    Pause(bool),
    Done(Result<(), String>),
    Settings,
    Open(u64),
    Look,
    CloseNotice,
    Close,
    /// A press on the window itself must not go through it.
    Nothing,
}

/// An entry and the words it is found by.
struct Line {
    entry: Entry,
    folded: String,
    /// What is shown of it.
    first: String,
    below: String,
}

impl Line {
    fn new(entry: Entry) -> Self {
        let (first, below, words) = match &entry.what {
            What::Text(s) => {
                let (first, rest) = two_lines(s);
                (first, rest, s.clone())
            }
            What::Files(all) => {
                let paths: Vec<String> = all.iter().map(|f| path(f)).collect();
                let name = |p: &String| p.trim_end_matches('/').rsplit('/').next().unwrap_or(p).to_string();
                let names = paths.iter().map(name).collect::<Vec<_>>().join(", ");
                let dir = paths[0].trim_end_matches('/').rsplit_once('/').map_or("", |(d, _)| d);
                let home = files::home().to_string_lossy().into_owned();
                let dir = dir.strip_prefix(&home).map_or(dir.to_string(), |d| format!("~{d}"));
                let below = if paths.len() > 1 {
                    format!("{} · {dir}", many(paths.len(), tr("fil", "file"), tr("filer", "files")))
                } else {
                    dir
                };
                (names, below, paths.join(" "))
            }
            What::Picture { kind, width, height, bytes } => {
                let kind = kind.trim_start_matches("image/").to_uppercase();
                let first = format!("{} {width} × {height}", tr("Bild", "Picture"));
                (first, format!("{kind} · {}", size(*bytes)), format!("{} {kind}", tr("bild", "picture")))
            }
        };
        // Long enough to find what one remembers, short enough to search as one writes.
        let words: String = words.chars().take(20_000).collect();
        Self { folded: fold(&words), first, below, entry }
    }
}

/// The first line with something on it, and what comes after it.
fn two_lines(s: &str) -> (String, String) {
    let mut lines = s.lines().map(str::trim).filter(|l| !l.is_empty());
    let cut = |l: &str| l.chars().take(300).collect::<String>().replace('\t', " ");
    let first = lines.next().map(cut).unwrap_or_default();
    let rest = lines.take(3).map(cut).collect::<Vec<_>>().join("  ");
    (first, rest)
}

/// Something that can be opened in the browser.
fn address(e: &Entry) -> Option<&str> {
    let What::Text(s) = &e.what else { return None };
    let s = s.trim();
    let web = s.starts_with("https://") || s.starts_with("http://");
    (web && !s.contains(char::is_whitespace)).then_some(s)
}

pub struct Clipboard {
    core: app::Core,
    id: window::Id,
    settings: Settings,
    dir: PathBuf,
    changed: Option<SystemTime>,
    lines: Vec<Line>,
    /// The places in `lines` that match, in order.
    shown: Vec<usize>,
    search: String,
    kind: Kind,
    chosen: usize,
    options: bool,
    notice: Option<String>,
}

pub fn run() -> Result<(), String> {
    let settings = cosmic::app::Settings::default().no_main_window(true).exit_on_close(false).transparent(true);
    cosmic::app::run::<Clipboard>(settings, ()).map_err(|e| e.to_string())
}

impl Clipboard {
    /// Read the history again, if it is another than before.
    fn look(&mut self) {
        let changed = fs::metadata(self.dir.join("history.json")).and_then(|m| m.modified()).ok();
        if changed.is_some() && changed == self.changed {
            return;
        }
        self.changed = changed;
        self.lines = store::read(&self.dir).into_iter().map(Line::new).collect();
        self.sift();
    }

    fn sift(&mut self) {
        let search = fold(&self.search);
        let fits = |l: &Line| self.kind.has(&l.entry) && found(&l.folded, &search);
        self.shown = self.lines.iter().enumerate().filter(|(_, l)| fits(l)).map(|(i, _)| i).collect();
        self.chosen = self.chosen.min(self.shown.len().min(SHOWN).saturating_sub(1));
    }

    fn chosen(&self) -> Option<&Entry> {
        self.shown.get(self.chosen).map(|i| &self.lines[*i].entry)
    }

    fn scroll(&self) -> app::Task<Message> {
        let last = self.shown.len().min(SHOWN).saturating_sub(1).max(1);
        let y = self.chosen as f32 / last as f32;
        scrollable::snap_to(widget::Id::new(LIST), scrollable::RelativeOffset { x: None, y: Some(y) })
    }

    fn ask(what: Ask) -> app::Task<Message> {
        work::app(move || watch::ask(&what), Message::Done)
    }

    fn close(&self) -> app::Task<Message> {
        destroy_layer_surface(self.id).chain(cosmic::iced::exit())
    }

    fn line<'a>(&'a self, place: usize, line: &'a Line) -> Element<'a, Message> {
        let e = &line.entry;
        let front: Element<'_, Message> = match &e.what {
            What::Picture { .. } => container(
                widget::image(widget::image::Handle::from_path(store::small(&self.dir, e.id)))
                    .content_fit(ContentFit::Contain)
                    .height(LINE - 16.0),
            )
            .center(LINE - 16.0)
            .into(),
            What::Files(_) => hollow(named("text-x-generic-symbolic", 20), LINE - 16.0, LINE - 16.0, 8.0),
            What::Text(_) if address(e).is_some() => {
                hollow(named("web-browser-symbolic", 20), LINE - 16.0, LINE - 16.0, 8.0)
            }
            What::Text(_) => space::horizontal().width(0).into(),
        };
        let when = ago(e.time);
        let below = if line.below.is_empty() { when } else { format!("{when} · {}", line.below) };
        let words = column![one(text::body(line.first.as_str())), soft_one(below)].spacing(4).width(Length::Fill);
        let mut inside = row![].spacing(12).align_y(Alignment::Center).height(LINE - 16.0);
        if !matches!(e.what, What::Text(_)) || address(e).is_some() {
            inside = inside.push(front);
        }
        inside = inside.push(words);
        let on = place == self.chosen;
        let mut all = row![container(line_button(inside, on, Message::Use(e.id))).width(Length::Fill)]
            .spacing(2)
            .align_y(Alignment::Center);
        if address(e).is_some() {
            let label = tr("Öppna i webbläsaren", "Open in the browser");
            all = all.push(tool(named("web-browser-symbolic", 16), 32.0, label, false, Some(Message::Open(e.id))));
        }
        let label = if e.pinned { tr("Lossa", "Unpin") } else { tr("Fäst, så att den blir kvar", "Pin, so that it stays") };
        all = all.push(tool(named("pin-symbolic", 16), 32.0, label, e.pinned, Some(Message::Pin(e.id))));
        all = all.push(tool(
            named("edit-delete-symbolic", 16), 32.0, tr("Ta bort", "Remove"), false, Some(Message::Remove(e.id)),
        ));
        all.into()
    }

    fn list(&self) -> Element<'_, Message> {
        if self.shown.is_empty() {
            let (title, below) = if self.lines.is_empty() {
                (
                    tr("Inget är kopierat än", "Nothing has been copied yet"),
                    tr("Det du kopierar hamnar här. Lösenord tas inte med.",
                       "What you copy ends up here. Passwords are left out."),
                )
            } else {
                (tr("Inget hittades", "Nothing was found"), tr("Prova ett annat ord.", "Try another word."))
            };
            return style::empty(named("edit-paste-symbolic", 48), title, below, None);
        }
        let mut list = column![].spacing(2);
        for (place, i) in self.shown.iter().take(SHOWN).enumerate() {
            list = list.push(self.line(place, &self.lines[*i]));
        }
        if self.shown.len() > SHOWN {
            let more = format!("{} {}", self.shown.len() - SHOWN, tr("till: sök för att hitta dem", "more: search to find them"));
            list = list.push(container(soft(more)).center_x(Length::Fill).padding(8));
        }
        scrollable(container(list).padding([0, 14, 0, 0])).id(widget::Id::new(LIST)).height(Length::Fill).into()
    }

    fn options(&self) -> Element<'_, Message> {
        let choice = |title, below, on: bool, press: fn(bool) -> Message| {
            row![
                column![text::body(title), soft(below)].spacing(2).width(Length::Fill),
                toggler(on).on_toggle(press),
            ]
            .spacing(GAP)
            .align_y(Alignment::Center)
        };
        let keep = choice(
            tr("Behåll efter utloggning", "Keep after logging out"),
            tr("Annars finns historiken bara i minnet. På disken kommer den även med i ögonblicksbilderna.",
               "Otherwise the history is only in memory. On the disk it also ends up in the snapshots."),
            self.settings.keep,
            Message::Keep,
        );
        let pause = choice(
            tr("Pausa", "Pause"),
            tr("Inget nytt sparas förrän du slår på den igen.", "Nothing new is saved until you turn it on again."),
            self.settings.paused,
            Message::Pause,
        );
        let clear = row![
            column![
                text::body(tr("Töm historiken", "Clear the history")),
                soft(tr("Det som är fäst blir kvar.", "What is pinned stays.")),
            ]
            .spacing(2)
            .width(Length::Fill),
            button::destructive(tr("Töm", "Clear")).on_press(Message::Clear),
        ]
        .spacing(GAP)
        .align_y(Alignment::Center);
        style::card(column![keep, pause, clear].spacing(16))
    }
}

impl cosmic::Application for Clipboard {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = "lfs.ainative.Clipboard";

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(core: app::Core, (): ()) -> (Self, app::Task<Message>) {
        let settings: Settings = files::load(&store::settings_file());
        let id = window::Id::unique();
        let mut app = Self {
            core,
            id,
            dir: store::dir(&settings),
            settings,
            changed: None,
            lines: Vec::new(),
            shown: Vec::new(),
            search: String::new(),
            kind: Kind::All,
            chosen: 0,
            options: false,
            notice: None,
        };
        app.look();
        let surface = get_layer_surface(SctkLayerSurfaceSettings {
            id,
            layer: Layer::Overlay,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            // The whole screen, so that a press beside it can close it.
            anchor: Anchor::all(),
            namespace: "ai-clipboard".into(),
            size: Some((None, None)),
            size_limits: Limits::NONE.min_width(1.0).min_height(1.0),
            ..Default::default()
        });
        (app, surface)
    }

    fn subscription(&self) -> Subscription<Message> {
        let keys = event::listen_with(|event, _, _| match event {
            Event::PlatformSpecific(PlatformSpecific::Wayland(wayland::Event::Layer(e, ..))) => match e {
                wayland::LayerEvent::Focused => Some(Message::Ready),
                // Something else was pressed: it is no longer wanted.
                wayland::LayerEvent::Unfocused => Some(Message::Close),
                wayland::LayerEvent::Done => None,
            },
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => match key {
                Key::Named(Named::ArrowDown) => Some(Message::Step(1)),
                Key::Named(Named::ArrowUp) => Some(Message::Step(-1)),
                Key::Named(Named::PageDown) => Some(Message::Step(6)),
                Key::Named(Named::PageUp) => Some(Message::Step(-6)),
                Key::Named(Named::Escape) => Some(Message::Close),
                Key::Named(Named::Delete) if modifiers.shift() || modifiers.control() => Some(Message::RemoveChosen),
                Key::Character(c) if modifiers.control() && c.eq_ignore_ascii_case("p") => Some(Message::PinChosen),
                _ => None,
            },
            _ => None,
        });
        let look = cosmic::iced::time::every(Duration::from_millis(700)).map(|_| Message::Look);
        Subscription::batch([keys, look])
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        match message {
            Message::Ready => return text_input::focus(widget::Id::new(FIELD)),
            Message::Search(s) => {
                self.search = s;
                self.chosen = 0;
                self.sift();
                return self.scroll();
            }
            Message::Kind(k) => {
                self.kind = k;
                self.chosen = 0;
                self.sift();
                return Task::batch([self.scroll(), text_input::focus(widget::Id::new(FIELD))]);
            }
            Message::Step(by) => {
                let last = self.shown.len().min(SHOWN).saturating_sub(1);
                self.chosen = self.chosen.saturating_add_signed(by).min(last);
                return self.scroll();
            }
            Message::Use(id) => return work::app(move || watch::ask(&Ask::Use(id)), Message::Copied),
            Message::UseChosen => {
                if let Some(id) = self.chosen().map(|e| e.id) {
                    return self.update(Message::Use(id));
                }
            }
            Message::Copied(Ok(())) | Message::Close => return self.close(),
            Message::Remove(id) => return Self::ask(Ask::Remove(id)),
            Message::RemoveChosen => {
                if let Some(id) = self.chosen().map(|e| e.id) {
                    return Self::ask(Ask::Remove(id));
                }
            }
            Message::Pin(id) => return Self::ask(Ask::Pin(id)),
            Message::PinChosen => {
                if let Some(id) = self.chosen().map(|e| e.id) {
                    return Self::ask(Ask::Pin(id));
                }
            }
            Message::Clear => return Self::ask(Ask::Clear),
            Message::Keep(on) => return Self::ask(Ask::Keep(on)),
            Message::Pause(on) => return Self::ask(Ask::Pause(on)),
            Message::Done(r) => {
                self.notice = r.err().map(|e| format!("{} {e}", tr("Det gick inte:", "It did not work:")));
                // Where it is may have changed too.
                self.settings = files::load(&store::settings_file());
                self.dir = store::dir(&self.settings);
                self.changed = None;
                self.look();
            }
            Message::Copied(Err(e)) => {
                self.notice = Some(format!("{} {e}", tr("Kunde inte kopiera:", "Could not copy:")));
            }
            Message::Settings => self.options = !self.options,
            Message::Open(id) => {
                let entry = self.lines.iter().map(|l| &l.entry).find(|e| e.id == id);
                if let Some(a) = entry.and_then(address) {
                    match outside::open(a) {
                        Ok(()) => return self.close(),
                        Err(e) => self.notice = Some(e),
                    }
                }
            }
            Message::Look => self.look(),
            Message::CloseNotice => self.notice = None,
            Message::Nothing => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        space::horizontal().into()
    }

    fn view_window(&self, _: window::Id) -> Element<'_, Message> {
        let field = text_input::search_input(tr("Sök bland det du kopierat", "Search what you have copied"), &self.search)
            .id(widget::Id::new(FIELD))
            .always_active()
            .on_input(Message::Search)
            .on_submit(|_| Message::UseChosen)
            .width(Length::Fill);
        let gear = named("emblem-system-symbolic", 16);
        let top = row![field, tool(gear, 36.0, tr("Inställningar", "Settings"), self.options, Some(Message::Settings))]
            .spacing(8)
            .align_y(Alignment::Center);
        let mut kinds = row![].spacing(6).align_y(Alignment::Center);
        for k in Kind::ALL {
            kinds = kinds.push(chip(k.name(), k == self.kind, Message::Kind(k)));
        }
        if self.settings.paused {
            kinds = kinds.push(space::horizontal()).push(
                row![
                    colored(named("media-playback-pause-symbolic", 16), |t| t.cosmic().warning_text_color().into()),
                    text::caption(tr("Pausad", "Paused")),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        let mut page = column![top, kinds].spacing(12);
        if let Some(n) = &self.notice {
            page = page.push(notice(n, Message::CloseNotice));
        }
        if self.options {
            page = page.push(self.options());
        }
        page = page.push(self.list());
        let help = tr("Enter kopierar · Ctrl+P fäster · Skift+Delete tar bort · Esc stänger",
                      "Enter copies · Ctrl+P pins · Shift+Delete removes · Esc closes");
        page = page.push(container(soft(help)).center_x(Length::Fill));
        let page = container(page)
            .padding(16)
            .width(Length::Fill)
            .height(Length::Fill)
            .max_width(WIDE)
            .max_height(HIGH)
            .class(theme::Container::custom(|t: &Theme| {
                let c = t.cosmic();
                container::Style {
                    background: Some(Background::Color(c.background(false).base.into())),
                    text_color: Some(c.on_bg_color().into()),
                    icon_color: Some(c.on_bg_color().into()),
                    border: Border {
                        radius: c.corner_radii.radius_m.into(),
                        width: 1.0,
                        color: Color { a: 0.2, ..c.on_bg_color().into() },
                    },
                    ..Default::default()
                }
            }));
        let page = mouse_area(page).on_press(Message::Nothing);
        mouse_area(container(page).center(Length::Fill).padding(24)).on_press(Message::Close).into()
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        let c = theme::active();
        let ink: Color = c.cosmic().on_bg_color().into();
        Some(cosmic::iced::theme::Style { background_color: Color::TRANSPARENT, text_color: ink, icon_color: ink })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Entry {
        Entry { id: 1, time: 0, pinned: false, what: What::Text(s.into()) }
    }

    #[test]
    fn what_is_shown() {
        assert_eq!(two_lines("\n  ett\n\ntvå\n tre"), ("ett".into(), "två  tre".into()));
        let f = What::Files(vec!["file:///srv/a%20b.txt".into(), "file:///srv/c".into()]);
        let l = Line::new(Entry { what: f, ..text("") });
        assert_eq!(l.first, "a b.txt, c");
        assert!(l.below.ends_with("· /srv"), "{}", l.below);
    }

    #[test]
    fn web_addresses() {
        assert_eq!(address(&text(" https://a.se/b\n")), Some("https://a.se/b"));
        assert_eq!(address(&text("https://a.se och mer")), None);
        assert_eq!(address(&text("javascript:alert(1)")), None);
    }
}
