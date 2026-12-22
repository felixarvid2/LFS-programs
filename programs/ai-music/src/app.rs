//! The window: albums, artists, songs and the queue, and at the bottom what
//! is playing.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use ai_shared::{
    files,
    style::{self, GAP, hollow, line_button, lit, named, notice, one, soft, soft_one, symbol, tool},
    words::{clock, fold, found, many, tr},
    work,
};
use cosmic::{
    Application as _, ApplicationExt, Element, Task, app,
    dialog::file_chooser::open::Dialog,
    iced::{
        Alignment, ContentFit, Event, Length, Size, Subscription, event,
        keyboard::{self, Key, key::Named},
        widget::{column, row, scrollable},
        window,
    },
    theme,
    widget::{self, button, container, icon, nav_bar, responsive, slider, space, text, text_input},
};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use serde::{Deserialize, Serialize};

use crate::{
    keys::{self, Wish},
    library::{self, Album, Library, Song},
    one::{self, Told},
    queue::{Queue, Repeat},
    sound::Sound,
};

const SHUFFLE: &[u8] = include_bytes!("../icons/shuffle.svg");
const REPEAT: &[u8] = include_bytes!("../icons/repeat.svg");
const REPEAT_ONE: &[u8] = include_bytes!("../icons/repeat-one.svg");
const QUEUE: &[u8] = include_bytes!("../icons/queue.svg");
const ALBUM: &[u8] = include_bytes!("../icons/album.svg");

const SEARCH: &str = "search";
const LIST: &str = "list";
/// A line with a song, and what is written below the cover of an album.
const LINE: f32 = 56.0;
const BELOW: f32 = 60.0;
/// The part with the cover at the top of an album's page.
const TOP: f32 = 204.0;

#[derive(Debug, Clone, PartialEq)]
enum Page {
    Albums,
    Artists,
    Songs,
    Queue,
    /// The name and the artist, since places change when files are added.
    Album(String, String),
    Artist(String),
}

#[derive(Debug, Clone)]
pub enum Message {
    Known(Library),
    Scanned(Option<Library>),
    Opened(Vec<Arc<Song>>),
    Restored { songs: Vec<Arc<Song>>, at: usize, mixed: bool },
    Folder,
    Chosen(Option<PathBuf>),
    Tick,
    Wish(Wish),
    Told(Told),
    Search(String),
    Scroll(f32),
    Size(Size),
    Focused,
    Key(Key, keyboard::Modifiers),
    Album(usize),
    Artist(usize),
    Back,
    /// Play what is shown, from this one on.
    Song(usize),
    PlayAll { mixed: bool },
    AddAll,
    Add(usize),
    Go(usize),
    Remove(usize),
    Drag(f64),
    Drop,
    CloseNotice,
    Close,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    folder: Option<PathBuf>,
    volume: f32,
    repeat: Repeat,
    shuffle: bool,
    queue: Vec<PathBuf>,
    at: usize,
    seconds: f64,
}

impl Default for Saved {
    fn default() -> Self {
        Self { folder: None, volume: 1.0, repeat: Repeat::Off, shuffle: false, queue: vec![], at: 0, seconds: 0.0 }
    }
}

fn saved_file() -> PathBuf {
    files::state_dir().join("ai-music/state.json")
}

pub struct Music {
    core: app::Core,
    nav: nav_bar::Model,
    page: Page,
    library: Library,
    loaded: bool,
    scanning: bool,
    scanned: Instant,
    folder: Option<PathBuf>,
    search: String,
    /// The places of what the page shows, after searching.
    shown: Vec<usize>,
    offset: f32,
    size: Size,
    sound: Sound,
    queue: Queue,
    /// The number of what is heard, and of what follows it.
    current: u64,
    coming: Option<(u64, usize)>,
    counter: u64,
    playing: bool,
    /// Where it is, and where the slider is held.
    at: f64,
    drag: Option<f64>,
    /// So many in a row that could not be played.
    failed: usize,
    volume: f32,
    keys: tokio::sync::mpsc::UnboundedSender<keys::State>,
    notice: Option<String>,
}

pub struct Flags {
    files: Vec<PathBuf>,
}

pub fn run(files: Vec<PathBuf>) -> Result<(), String> {
    let settings = cosmic::app::Settings::default()
        .size(Size::new(1040.0, 720.0))
        .size_limits(cosmic::iced::Limits::NONE.min_width(420.0).min_height(360.0))
        .exit_on_close(false);
    cosmic::app::run::<Music>(settings, Flags { files }).map_err(|e| e.to_string())
}

/// Songs for files and folders that somebody wants to open.
fn songs_at(paths: &[PathBuf]) -> Vec<Arc<Song>> {
    let mut all = Vec::new();
    for p in paths {
        if p.is_dir() {
            library::find(p, 0, &mut all);
        } else {
            all.push(p.clone());
        }
    }
    all.iter().filter_map(|p| library::read(p)).map(Arc::new).collect()
}

fn stream<T: Send + 'static>(from: UnboundedReceiver<T>, to: fn(T) -> Message) -> app::Task<Message> {
    Task::stream(from).map(move |t| cosmic::Action::App(to(t)))
}

impl Music {
    fn dir(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(|| files::user_dir("MUSIC", "Music"))
    }

    fn scan(&mut self) -> app::Task<Message> {
        if self.scanning {
            return Task::none();
        }
        self.scanning = true;
        let dir = self.dir();
        work::app(move || library::scan(&dir), Message::Scanned)
    }

    fn save(&self) {
        let saved = Saved {
            folder: self.folder.clone(),
            volume: self.volume,
            repeat: self.queue.repeat,
            shuffle: self.queue.shuffled(),
            queue: self.queue.songs().iter().map(|s| s.path.clone()).collect(),
            at: self.queue.at(),
            seconds: self.at,
        };
        if let Err(e) = files::save(&saved_file(), &saved) {
            eprintln!("ai-music: {e}");
        }
    }

    // What is playing.

    fn number(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// Play this place in the queue from this second.
    fn play_at(&mut self, place: usize, seconds: f64) {
        self.queue.go(place);
        let Some(song) = self.queue.now().cloned() else { return };
        self.current = self.number();
        self.at = seconds;
        self.playing = true;
        self.sound.pause(false);
        self.sound.play((self.current, song.path.clone()), seconds);
        self.arm();
        self.save();
        self.tell(true);
    }

    /// Say what follows, whenever that may have changed.
    fn arm(&mut self) {
        let next = self.queue.after();
        self.coming = next.map(|p| (self.number(), p));
        let song = self.coming.and_then(|(id, p)| Some((id, self.queue.songs().get(p)?.path.clone())));
        self.sound.next(self.current, song);
    }

    fn pause(&mut self, on: bool) {
        if self.queue.now().is_none() || self.playing != on {
            return;
        }
        // Nothing has been played yet since it was started, or it is over.
        if !on && (self.current == 0 || self.sound.now().ended) {
            let from = if self.sound.now().ended { 0.0 } else { self.at };
            return self.play_at(self.queue.at(), from);
        }
        self.playing = !on;
        self.sound.pause(on);
        if on {
            self.at = self.sound.now().at;
            self.save();
        }
        self.tell(false);
    }

    fn seek(&mut self, to: f64) {
        let Some(song) = self.queue.now() else { return };
        self.at = to.clamp(0.0, (song.seconds - 0.2).max(0.0));
        if self.current != 0 {
            self.sound.seek(self.at);
        }
        self.tell(true);
    }

    fn step(&mut self, on: bool) {
        // As on every player: first back to the beginning.
        if !on && self.at > 3.0 {
            return self.seek(0.0);
        }
        match if on { self.queue.later() } else { self.queue.earlier() } {
            Some(p) => self.play_at(p, 0.0),
            None if !on => self.seek(0.0),
            None => {}
        }
    }

    fn tick(&mut self) {
        if let Some((id, why)) = self.sound.problem() {
            if id == 0 {
                self.playing = false;
                self.notice = Some(format!("{} {why}", tr("Ljudet går inte att öppna:", "The sound cannot be opened:")));
                self.sound.pause(true);
                return;
            }
            let place = match self.coming {
                Some((c, p)) if c == id => p,
                _ => self.queue.at(),
            };
            let title = self.queue.songs().get(place).map(|s| s.title.clone()).unwrap_or_default();
            self.notice = Some(format!("{} ”{title}”: {why}", tr("Kunde inte spela", "Could not play")));
            self.failed += 1;
        }
        if !self.playing {
            return;
        }
        let now = self.sound.now();
        if now.song != self.current
            && let Some((id, place)) = self.coming
            && id == now.song
        {
            self.current = id;
            self.queue.go(place);
            self.arm();
            self.save();
        }
        if now.ended {
            // The next one could not be opened in time, or this was the last.
            let next = if self.failed > 0 { self.queue.later() } else { self.coming.map(|c| c.1) };
            match next {
                Some(p) if self.failed <= self.queue.songs().len() => return self.play_at(p, 0.0),
                _ => {
                    self.playing = false;
                    self.at = 0.0;
                    self.failed = 0;
                }
            }
        } else if now.song == self.current {
            self.at = now.at;
            if now.at > 0.5 {
                self.failed = 0;
            }
        }
        self.tell(false);
    }

    fn tell(&self, jumped: bool) {
        let _ = self.keys.send(keys::State {
            song: self.queue.now().cloned(),
            playing: self.playing,
            at: self.at,
            jumped,
            next: self.queue.later().is_some(),
            previous: self.queue.now().is_some(),
            shuffle: self.queue.shuffled(),
            repeat: self.queue.repeat,
            volume: self.volume,
        });
    }

    fn wish(&mut self, w: Wish) {
        match w {
            Wish::Play => self.pause(false),
            Wish::Pause => self.pause(true),
            Wish::PlayPause => self.pause(self.playing),
            Wish::Stop => {
                self.pause(true);
                self.seek(0.0);
            }
            Wish::Next => self.step(true),
            Wish::Previous => self.step(false),
            Wish::Seek(to) => self.seek(to),
            Wish::Skip(by) => self.seek(self.at + by),
            Wish::Shuffle(on) => {
                self.queue.shuffle(on);
                self.arm();
                self.sift();
                self.tell(false);
            }
            Wish::Repeat(r) => {
                self.queue.repeat = r;
                self.arm();
                self.tell(false);
            }
            Wish::Volume(v) => {
                self.volume = v.clamp(0.0, 1.0);
                self.sound.volume(self.volume);
                self.tell(false);
            }
        }
    }

    // What is shown.

    fn album(&self) -> Option<&Album> {
        let Page::Album(name, artist) = &self.page else { return None };
        self.library.albums.iter().find(|a| a.name == *name && a.artist == *artist)
    }

    fn sift(&mut self) {
        let search = fold(&self.search);
        let l = &self.library;
        self.shown = match &self.page {
            Page::Albums => (0..l.albums.len()).filter(|i| found(&l.albums[*i].folded, &search)).collect(),
            Page::Artists => (0..l.artists.len()).filter(|i| found(&fold(&l.artists[*i].0), &search)).collect(),
            Page::Songs => (0..l.songs.len()).filter(|i| found(&l.folded[*i], &search)).collect(),
            Page::Queue => (0..self.queue.songs().len()).collect(),
            Page::Album(..) => (0..self.album().map_or(0, |a| a.songs.len())).collect(),
            Page::Artist(name) => l.artists.iter().find(|a| a.0 == *name).map(|a| a.1.clone()).unwrap_or_default(),
        };
    }

    /// The songs of the page, in the order they are shown.
    fn songs(&self) -> Vec<Arc<Song>> {
        match &self.page {
            Page::Songs => self.shown.iter().map(|i| self.library.songs[*i].clone()).collect(),
            Page::Queue => self.queue.songs().to_vec(),
            Page::Album(..) => self.album().map(|a| a.songs.clone()).unwrap_or_default(),
            Page::Albums | Page::Artist(_) => {
                self.shown.iter().flat_map(|i| self.library.albums[*i].songs.iter().cloned()).collect()
            }
            Page::Artists => self
                .shown
                .iter()
                .flat_map(|i| &self.library.artists[*i].1)
                .flat_map(|i| self.library.albums[*i].songs.iter().cloned())
                .collect(),
        }
    }

    fn show(&mut self, page: Page) -> app::Task<Message> {
        let place = match page {
            Page::Albums | Page::Album(..) => 0,
            Page::Artists | Page::Artist(_) => 1,
            Page::Songs => 2,
            Page::Queue => 3,
        };
        self.nav.activate_position(place);
        self.page = page;
        self.offset = 0.0;
        self.sift();
        scrollable::snap_to(widget::Id::new(LIST), scrollable::RelativeOffset { x: None, y: Some(0.0) })
    }

    fn renew(&mut self, l: Library) -> app::Task<Message> {
        self.library = l;
        self.loaded = true;
        let gone = matches!(self.page, Page::Album(..)) && self.album().is_none();
        if gone {
            return self.show(Page::Albums);
        }
        self.sift();
        Task::none()
    }

    fn cover<'a>(&self, id: Option<u64>, side: f32) -> Element<'a, Message> {
        match id {
            Some(id) => container(
                widget::image(widget::image::Handle::from_path(library::cover_file(id)))
                    .content_fit(ContentFit::Contain)
                    .border_radius([if side > 100.0 { 8.0 } else { 6.0 }; 4])
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .width(side)
            .height(side)
            .into(),
            None => hollow(named("emblem-music-symbolic", (side / 3.0) as u16), side, side, 8.0),
        }
    }

    /// Only the lines that can be seen: thousands of songs would be slow.
    fn lines<'a>(
        &'a self, top: Option<(Element<'a, Message>, f32)>, count: usize, high: f32, size: Size,
        line: impl Fn(usize) -> Element<'a, Message>,
    ) -> Element<'a, Message> {
        let above = top.as_ref().map_or(0.0, |t| t.1);
        let first = (((self.offset - above) / high).floor() as i64 - 2).max(0) as usize;
        let first = first.min(count);
        let last = (first + (size.height / high) as usize + 6).min(count);
        let mut all = column![];
        if let Some((e, h)) = top {
            all = all.push(container(e).height(h));
        }
        all = all.push(space::vertical().height(first as f32 * high));
        for i in first..last {
            all = all.push(container(line(i)).height(high).width(Length::Fill));
        }
        all = all.push(space::vertical().height((count - last) as f32 * high));
        scrollable(container(all).padding([0, 14, 12, 0]))
            .id(widget::Id::new(LIST))
            .on_scroll(|v| Message::Scroll(v.absolute_offset().y))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn album_grid(&self, size: Size, top: Option<(Element<'static, Message>, f32)>) -> Element<'_, Message> {
        let wide = size.width - 14.0;
        let columns = ((wide + GAP) / (168.0 + GAP)).floor().max(2.0) as usize;
        let side = ((wide - GAP * (columns - 1) as f32) / columns as f32).floor();
        let rows = self.shown.len().div_ceil(columns);
        self.lines(top.map(|(e, h)| (e.into(), h)), rows, side + BELOW, size, move |r| {
            let mut line = row![].spacing(GAP);
            for i in self.shown.iter().skip(r * columns).take(columns) {
                let a = &self.library.albums[*i];
                let words = column![one(text::body(a.name.as_str())), soft_one(a.artist.as_str())].spacing(2);
                let card = column![self.cover(a.cover, side - 12.0), words].spacing(8).width(side - 12.0);
                line = line.push(style::card_button(card, 6, Length::Fixed(side + BELOW - GAP), false, Message::Album(*i)));
            }
            // As wide as in the rows above.
            for _ in self.shown.len().saturating_sub(r * columns)..columns {
                line = line.push(space::horizontal().width(Length::Fill));
            }
            line.into()
        })
    }

    fn song_line<'a>(&'a self, i: usize, s: &'a Arc<Song>, wide: bool) -> Element<'a, Message> {
        let (queue, album) = (self.page == Page::Queue, matches!(self.page, Page::Album(..)));
        let on = match queue {
            true => i == self.queue.at(),
            false => self.queue.now().is_some_and(|n| n.path == s.path),
        };
        let front: Element<'_, Message> = if on {
            let icon = if self.playing { "audio-volume-high-symbolic" } else { "media-playback-pause-symbolic" };
            style::colored(named(icon, 16), |t| t.cosmic().accent_text_color().into())
        } else if album {
            soft(if s.track > 0 { s.track.to_string() } else { "·".into() })
        } else {
            self.cover(s.cover, 40.0)
        };
        let title = one(text::body(s.title.as_str()));
        let title = if on { lit(title) } else { title };
        let mut inside = row![
            container(front).center_x(40).center_y(40),
            column![title, soft_one(s.artist())].spacing(2).width(Length::FillPortion(3)),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .height(40);
        if wide && !album {
            inside = inside.push(container(soft_one(s.album.as_str())).width(Length::FillPortion(2)));
        }
        if s.seconds > 0.0 {
            inside = inside.push(soft(clock(s.seconds)));
        }
        let press = if queue { Message::Go(i) } else { Message::Song(i) };
        let (icon, label, act) = if queue {
            ("list-remove-symbolic", tr("Ta bort ur kön", "Remove from the queue"), Message::Remove(i))
        } else {
            ("list-add-symbolic", tr("Lägg i kön", "Add to the queue"), Message::Add(i))
        };
        row![
            container(line_button(inside, queue && on, press)).width(Length::Fill),
            tool(named(icon, 16), 32.0, label, false, Some(act)),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    }

    /// The buttons that play everything on the page.
    fn buttons<'a>(&self) -> Element<'a, Message> {
        row![
            button::suggested(tr("Spela", "Play"))
                .leading_icon(icon::from_name("media-playback-start-symbolic").size(16))
                .on_press(Message::PlayAll { mixed: false }),
            button::standard(tr("Blanda", "Shuffle"))
                .leading_icon(symbolic(SHUFFLE))
                .on_press(Message::PlayAll { mixed: true }),
            button::standard(tr("Lägg i kön", "Add to the queue")).on_press(Message::AddAll),
        ]
        .spacing(8)
        .into()
    }

    fn body(&self, size: Size) -> Element<'_, Message> {
        let wide = size.width > 620.0;
        if self.shown.is_empty() {
            return self.nothing();
        }
        match &self.page {
            Page::Albums => self.album_grid(size, None),
            Page::Artists => self.lines(None, self.shown.len(), LINE + 8.0, size, |i| {
                let place = self.shown[i];
                let (name, albums) = &self.library.artists[place];
                let cover = albums.iter().find_map(|a| self.library.albums[*a].cover);
                let count = many(albums.len(), "album", tr("album", "albums"));
                line_button(
                    row![self.cover(cover, 48.0), column![one(text::body(name.as_str())), soft(count)].spacing(2)]
                        .spacing(12)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    false,
                    Message::Artist(place),
                )
            }),
            Page::Artist(name) => {
                let count = many(self.shown.len(), "album", tr("album", "albums"));
                let words = column![one(text::title2(name.clone())), soft(count)].spacing(4).width(Length::Fill);
                let top = row![words, self.buttons()].spacing(GAP).align_y(Alignment::Center);
                self.album_grid(size, Some((top.into(), 84.0)))
            }
            Page::Songs => self.lines(None, self.shown.len(), LINE, size, move |i| {
                self.song_line(i, &self.library.songs[self.shown[i]], wide)
            }),
            Page::Queue => self.lines(None, self.queue.songs().len(), LINE, size, move |i| {
                self.song_line(i, &self.queue.songs()[i], wide)
            }),
            Page::Album(..) => {
                let Some(a) = self.album() else { return self.nothing() };
                let minutes = (a.songs.iter().map(|s| s.seconds).sum::<f64>() / 60.0).round();
                let mut about = many(a.songs.len(), tr("låt", "song"), tr("låtar", "songs"));
                about = format!("{about} · {minutes} min");
                if a.year > 0 {
                    about = format!("{} · {about}", a.year);
                }
                let side = if wide { 180.0 } else { 120.0 };
                let words = column![
                    one(text::title2(a.name.as_str())),
                    one(text::heading(a.artist.as_str())),
                    soft(about),
                    space::vertical().height(4),
                    self.buttons(),
                ]
                .spacing(6)
                .width(Length::Fill);
                let top = row![self.cover(a.cover, side), words].spacing(24).align_y(Alignment::Center);
                self.lines(Some((top.into(), TOP)), a.songs.len(), LINE, size, move |i| {
                    self.song_line(i, &a.songs[i], wide)
                })
            }
        }
    }

    fn nothing(&self) -> Element<'_, Message> {
        let music = || named("emblem-music-symbolic", 48);
        if self.page == Page::Queue {
            let below = tr("Tryck på en låt eller ett album för att spela.", "Press a song or an album to play it.");
            return style::empty(symbol(QUEUE, 48), tr("Kön är tom", "The queue is empty"), below, None);
        }
        if !self.search.is_empty() {
            return style::empty(music(), tr("Inget hittades", "Nothing was found"), tr("Prova ett annat ord.", "Try another word."), None);
        }
        if self.scanning || !self.loaded {
            return container(soft(tr("Letar efter musik…", "Looking for music…"))).center(Length::Fill).into();
        }
        if !self.library.songs.is_empty() {
            let below = tr("Filerna saknar uppgifter om album. De finns under Låtar.",
                           "The files do not say which album they are from. They are under Songs.");
            return style::empty(music(), tr("Inga album", "No albums"), below, None);
        }
        let below = format!("{} {}", tr("Lägg musikfiler i", "Put music files in"), self.dir().display());
        let choose = button::standard(tr("Välj en annan mapp", "Choose another folder")).on_press(Message::Folder);
        style::empty(music(), tr("Ingen musik än", "No music yet"), below, Some(choose.into()))
    }

    fn bar(&self) -> Element<'_, Message> {
        let Some(song) = self.queue.now() else { return space::vertical().height(0).into() };
        let wide = self.size.width > 760.0;
        let at = self.drag.unwrap_or(self.at);
        let long = song.seconds.max(at).max(0.1);
        let small = |icon, label, on, m| tool(icon, 32.0, label, on, Some(m));
        let (repeat, label) = match self.queue.repeat {
            Repeat::Off => (REPEAT, tr("Upprepa", "Repeat")),
            Repeat::All => (REPEAT, tr("Upprepar allt", "Repeats everything")),
            Repeat::One => (REPEAT_ONE, tr("Upprepar låten", "Repeats the song")),
        };
        let (icon, press) = match self.playing {
            true => ("media-playback-pause-symbolic", tr("Pausa (blanksteg)", "Pause (space)")),
            false => ("media-playback-start-symbolic", tr("Spela (blanksteg)", "Play (space)")),
        };
        let mixed = self.queue.shuffled();
        let controls = row![
            small(symbol(SHUFFLE, 16), tr("Blanda", "Shuffle"), mixed, Message::Wish(Wish::Shuffle(!mixed))),
            small(named("media-skip-backward-symbolic", 16), tr("Föregående", "Previous"), false, Message::Wish(Wish::Previous)),
            tool(named(icon, 20), 40.0, press, true, Some(Message::Wish(Wish::PlayPause))),
            tool(named("media-skip-forward-symbolic", 16), 32.0, tr("Nästa", "Next"), false,
                 self.queue.later().map(|_| Message::Wish(Wish::Next))),
            small(symbol(repeat, 16), label, self.queue.repeat != Repeat::Off,
                  Message::Wish(Wish::Repeat(self.queue.repeat.after()))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let time = row![
            container(soft(clock(at))).align_right(44),
            slider(0.0..=long, at, Message::Drag).on_release(Message::Drop).step(0.1).width(Length::Fill),
            container(soft(clock(song.seconds))).width(44),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let words = column![one(text::body(song.title.as_str())), soft_one(song.artist())].spacing(2).width(Length::Fill);
        let what = row![self.cover(song.cover, 56.0), words].spacing(12).align_y(Alignment::Center);
        let middle = column![controls, time].spacing(2).align_x(Alignment::Center);
        let inside: Element<'_, Message> = if wide {
            let loud = match self.volume {
                0.0 => "audio-volume-muted-symbolic",
                v if v < 0.4 => "audio-volume-low-symbolic",
                v if v < 0.75 => "audio-volume-medium-symbolic",
                _ => "audio-volume-high-symbolic",
            };
            let volume = row![
                named(loud, 16),
                slider(0.0..=1.0, self.volume, |v| Message::Wish(Wish::Volume(v))).step(0.01_f32).width(110),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            row![
                container(what).width(Length::FillPortion(2)),
                container(middle).width(Length::FillPortion(3)),
                container(volume).align_right(Length::FillPortion(2)),
            ]
            .spacing(GAP)
            .align_y(Alignment::Center)
            .into()
        } else {
            column![what, middle].spacing(8).into()
        };
        container(inside).padding([10, 16]).width(Length::Fill).class(theme::Container::Card).into()
    }

    fn key(&mut self, key: &Key, with: keyboard::Modifiers) -> app::Task<Message> {
        match key {
            Key::Character(c) if c == " " => self.wish(Wish::PlayPause),
            Key::Named(Named::ArrowLeft) if with.alt() => return self.update(Message::Back),
            Key::Named(Named::ArrowRight) if with.control() => self.wish(Wish::Next),
            Key::Named(Named::ArrowLeft) if with.control() => self.wish(Wish::Previous),
            Key::Named(Named::ArrowRight) => self.wish(Wish::Skip(5.0)),
            Key::Named(Named::ArrowLeft) => self.wish(Wish::Skip(-5.0)),
            Key::Named(Named::F5) => return self.scan(),
            Key::Named(Named::Escape) if !self.search.is_empty() => return self.update(Message::Search(String::new())),
            Key::Named(Named::Escape) => return self.update(Message::Back),
            Key::Character(c) if with.control() => match c.to_lowercase().as_str() {
                "f" => return text_input::focus(widget::Id::new(SEARCH)),
                "q" | "w" => return self.update(Message::Close),
                _ => {}
            },
            _ => {}
        }
        Task::none()
    }

    fn open(&self, paths: Vec<PathBuf>) -> app::Task<Message> {
        work::app(move || songs_at(&paths), Message::Opened)
    }
}

fn symbolic(svg: &'static [u8]) -> icon::Handle {
    let mut h = icon::from_svg_bytes(svg);
    h.symbolic = true;
    h
}

impl cosmic::Application for Music {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = Flags;
    type Message = Message;
    const APP_ID: &'static str = "lfs.ainative.Music";

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(core: app::Core, flags: Flags) -> (Self, app::Task<Message>) {
        let saved: Saved = files::load(&saved_file());
        let nav = nav_bar::Model::builder()
            .insert(|b| b.text(tr("Album", "Albums")).icon(symbol(ALBUM, 16)).data(Page::Albums).activate())
            .insert(|b| b.text(tr("Artister", "Artists")).icon(named("system-users-symbolic", 16)).data(Page::Artists))
            .insert(|b| b.text(tr("Låtar", "Songs")).icon(named("emblem-music-symbolic", 16)).data(Page::Songs))
            .insert(|b| b.text(tr("Kö", "Queue")).icon(symbol(QUEUE, 16)).data(Page::Queue))
            .build();
        let (wishes, wished) = unbounded();
        let (told, tells) = unbounded();
        one::listen(told);
        let volume = saved.volume.clamp(0.0, 1.0);
        let mut app = Self {
            core,
            nav,
            page: Page::Albums,
            library: Library::default(),
            loaded: false,
            scanning: false,
            scanned: Instant::now(),
            folder: saved.folder,
            search: String::new(),
            shown: Vec::new(),
            offset: 0.0,
            size: Size::new(1040.0, 720.0),
            sound: Sound::new(volume),
            queue: Queue::default(),
            current: 0,
            coming: None,
            counter: 0,
            playing: false,
            at: saved.seconds.max(0.0),
            drag: None,
            failed: 0,
            volume,
            keys: keys::start(wishes),
            notice: None,
        };
        app.queue.repeat = saved.repeat;
        let mut tasks = vec![
            work::app(library::known, Message::Known),
            stream(wished, Message::Wish),
            stream(tells, Message::Told),
        ];
        // What was in the queue, or what is wanted now.
        if flags.files.is_empty() {
            let (at, paths, mixed) = (saved.at, saved.queue, saved.shuffle);
            tasks.push(work::app(
                move || {
                    let known = library::known();
                    let whole = paths.len();
                    let songs: Vec<Arc<Song>> = paths
                        .iter()
                        .filter_map(|p| known.at(p).or_else(|| library::read(p).map(Arc::new)))
                        .collect();
                    // With a file gone the places are not the same.
                    if songs.len() == whole { (songs, at, mixed) } else { (songs, 0, mixed) }
                },
                |(songs, at, mixed)| Message::Restored { songs, at, mixed },
            ));
        } else {
            tasks.push(app.open(flags.files));
        }
        if let Some(id) = app.core.main_window_id() {
            tasks.push(app.set_window_title(tr("Musik", "Music").into(), id));
        }
        (app, Task::batch(tasks))
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav)
    }

    fn on_nav_select(&mut self, id: nav_bar::Id) -> app::Task<Message> {
        match self.nav.data::<Page>(id).cloned() {
            Some(p) => self.show(p),
            None => Task::none(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let events = event::listen_with(|event, status, _| match event {
            Event::Window(window::Event::Focused) => Some(Message::Focused),
            Event::Window(window::Event::Resized(s)) => Some(Message::Size(s)),
            Event::Window(window::Event::FileDropped(paths)) => {
                Some(Message::Told(Told { files: paths, token: None }))
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) if status == event::Status::Ignored => {
                Some(Message::Key(key, modifiers))
            }
            _ => None,
        });
        if self.playing {
            let tick = cosmic::iced::time::every(Duration::from_millis(250)).map(|_| Message::Tick);
            Subscription::batch([events, tick])
        } else {
            events
        }
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Message> {
        self.core.main_window_is(id).then_some(Message::Close)
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        let mut start = Vec::new();
        if matches!(self.page, Page::Album(..) | Page::Artist(_)) {
            start.push(tool(named("go-previous-symbolic", 16), 32.0, tr("Tillbaka", "Back"), false, Some(Message::Back)));
        } else {
            // The field stays the same widget, and does not lose the keyboard.
            start.push(space::horizontal().width(0).into());
        }
        let mut field = text_input::search_input(tr("Sök musik", "Search music"), &self.search)
            .id(widget::Id::new(SEARCH))
            .on_input(Message::Search)
            .width(if self.size.width > 700.0 { 280.0 } else { 180.0 });
        if !self.search.is_empty() {
            field = field.on_clear(Message::Search(String::new()));
        }
        start.push(field.into());
        start
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        vec![tool(named("folder-open-symbolic", 16), 32.0, tr("Välj musikmapp", "Choose the music folder"), false, Some(Message::Folder))]
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        match message {
            Message::Known(l) => {
                let empty = l.songs.is_empty();
                let shown = self.renew(l);
                self.loaded = !empty;
                return Task::batch([shown, self.scan()]);
            }
            Message::Scanned(l) => {
                self.scanning = false;
                self.loaded = true;
                self.scanned = Instant::now();
                if let Some(l) = l {
                    return self.renew(l);
                }
            }
            Message::Restored { songs, at, mixed } => {
                // Something may already have been opened.
                if self.queue.now().is_none() && !songs.is_empty() {
                    if self.at > 0.0 && at == 0 && songs.first().is_some_and(|s| s.seconds < self.at) {
                        self.at = 0.0;
                    }
                    self.queue.set(songs, at);
                    if mixed {
                        self.queue.stay_shuffled();
                    }
                    self.sift();
                    self.tell(false);
                }
            }
            Message::Opened(songs) => {
                if songs.is_empty() {
                    self.notice = Some(tr("Där fanns ingen musik att spela.", "There was no music to play.").into());
                } else {
                    self.queue.set(songs, 0);
                    self.play_at(self.queue.at(), 0.0);
                    self.sift();
                }
            }
            Message::Folder => {
                let dialog = Dialog::new().title(tr("Välj musikmapp", "Choose the music folder").to_string());
                return Task::future(async move {
                    let to = dialog.open_folder().await.ok().and_then(|r| r.url().to_file_path().ok());
                    cosmic::Action::App(Message::Chosen(to))
                });
            }
            Message::Chosen(Some(p)) => {
                self.folder = Some(p);
                self.save();
                return self.scan();
            }
            Message::Chosen(None) => {}
            Message::Tick => self.tick(),
            Message::Wish(w) => self.wish(w),
            Message::Told(Told { files, token }) => {
                let mut tasks = Vec::new();
                if let (Some(token), Some(id)) = (token, self.core.main_window_id()) {
                    tasks.push(cosmic::iced::platform_specific::shell::commands::activation::activate(id, token));
                }
                if !files.is_empty() {
                    tasks.push(self.open(files));
                }
                return Task::batch(tasks);
            }
            Message::Search(s) => {
                self.search = s;
                let page = match self.page {
                    Page::Albums | Page::Artists | Page::Songs => self.page.clone(),
                    // One album has nothing to search in.
                    _ if self.search.is_empty() => return Task::none(),
                    _ => Page::Songs,
                };
                return self.show(page);
            }
            Message::Scroll(y) => self.offset = y,
            Message::Size(s) => self.size = s,
            Message::Focused => {
                if self.scanned.elapsed() > Duration::from_secs(60) {
                    return self.scan();
                }
            }
            Message::Key(key, with) => return self.key(&key, with),
            Message::Album(i) => {
                if let Some(a) = self.library.albums.get(i) {
                    let page = Page::Album(a.name.clone(), a.artist.clone());
                    return self.show(page);
                }
            }
            Message::Artist(i) => {
                if let Some((name, _)) = self.library.artists.get(i) {
                    let page = Page::Artist(name.clone());
                    return self.show(page);
                }
            }
            Message::Back => match self.page {
                Page::Album(..) => return self.show(Page::Albums),
                Page::Artist(_) => return self.show(Page::Artists),
                _ => {}
            },
            Message::Song(i) => {
                self.queue.set(self.songs(), i);
                self.play_at(self.queue.at(), 0.0);
            }
            Message::PlayAll { mixed } => {
                let songs = self.songs();
                if mixed {
                    self.queue.shuffle(true);
                    let first = songs.len().checked_sub(1).map_or(0, |n| crate::queue::any(n + 1));
                    self.queue.set(songs, first);
                } else {
                    self.queue.shuffle(false);
                    self.queue.set(songs, 0);
                }
                self.play_at(self.queue.at(), 0.0);
            }
            Message::AddAll => {
                self.queue.add(self.songs());
                self.arm();
                self.tell(false);
            }
            Message::Add(i) => {
                if let Some(s) = self.songs().get(i) {
                    self.queue.add(vec![s.clone()]);
                    self.arm();
                    self.tell(false);
                }
            }
            Message::Go(i) => self.play_at(i, 0.0),
            Message::Remove(i) => {
                let now = i == self.queue.at();
                self.queue.remove(i);
                if self.queue.now().is_none() {
                    self.playing = false;
                    self.sound.stop();
                } else if now && self.playing {
                    self.play_at(self.queue.at(), 0.0);
                } else if now {
                    (self.current, self.at) = (0, 0.0);
                } else {
                    self.arm();
                }
                self.sift();
                self.tell(false);
            }
            Message::Drag(to) => self.drag = Some(to),
            Message::Drop => {
                if let Some(to) = self.drag.take() {
                    self.seek(to);
                }
            }
            Message::CloseNotice => self.notice = None,
            Message::Close => {
                self.sound.pause(true);
                self.save();
                return cosmic::iced::exit();
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let mut page = column![].spacing(12);
        if let Some(n) = &self.notice {
            page = page.push(notice(n, Message::CloseNotice));
        }
        page = page.push(responsive(move |size| self.body(size)));
        if self.queue.now().is_some() {
            page = page.push(self.bar());
        }
        page.into()
    }
}
