//! The window: the picture, the ones beside it, and the tools when they are
//! wanted.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use ai_picture::{
    editor::{self, Editor},
    read::{self, Picture},
    save,
};
use ai_shared::{
    clip, files, outside,
    style::{self, GAP, empty, named, notice, soft, tool},
    trash::{self, Thrown},
    words::{date_time, size, tr},
    work,
};
use cosmic::{
    Application as _,
    ApplicationExt, Element, Task, app,
    dialog::file_chooser::{self, FileFilter},
    iced::{
        Alignment, Event, Length, Subscription, event,
        keyboard::{self, Key, key::Named},
        widget::{column, row},
        window,
    },
    theme,
    widget::{self, button, container, text},
};

use crate::folder;

/// Pictures so far away in the folder are kept in memory.
const NEAR: usize = 1;

#[derive(Debug, Clone)]
pub enum Message {
    Edit(editor::Message),
    Key(Key, keyboard::Modifiers),
    Scale(f32),
    Beside(PathBuf, Vec<PathBuf>),
    Read(PathBuf, Result<Picture, String>),
    /// The next picture of the animation, if this one is still shown.
    Tick(u64),
    Pause,
    Step(isize),
    First,
    Last,
    Tools,
    Info,
    Full,
    Choose,
    Chosen(Option<PathBuf>),
    Copy,
    Copied(Result<(), String>),
    Save,
    SaveCopy,
    Saved(PathBuf, bool, Result<(), String>),
    Throw,
    Back,
    Show,
    Close,
    /// About changes that are not saved.
    Keep,
    Drop,
    Wait,
    CloseNotice,
}

/// What somebody wanted to do when there were changes that were not saved.
#[derive(Debug, Clone, PartialEq)]
enum Then {
    Go(PathBuf),
    Close,
}

/// What is seen where the picture should be.
enum State {
    Nothing,
    Reading,
    Shown,
    Failed(String),
}

pub struct Viewer {
    core: app::Core,
    file: Option<PathBuf>,
    beside: Vec<PathBuf>,
    state: State,
    editor: Editor,
    /// The pictures nearest, already read.
    near: HashMap<PathBuf, Picture>,
    reading: Vec<PathBuf>,
    tools: bool,
    info: bool,
    full: bool,
    /// Which animation is running, which of its pictures is shown.
    run: u64,
    frame: usize,
    paused: bool,
    ask: Option<Then>,
    saving: bool,
    copied: bool,
    thrown: Option<Thrown>,
    notice: Option<String>,
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

impl Viewer {
    fn at(&self) -> Option<usize> {
        self.beside.iter().position(|p| Some(p) == self.file.as_ref())
    }

    fn shown(&self) -> bool {
        matches!(self.state, State::Shown)
    }

    /// Go to a file, or ask first about what is not saved.
    fn wish(&mut self, then: Then) -> app::Task<Message> {
        if self.shown() && self.editor.changed() {
            self.ask = Some(then);
            return Task::none();
        }
        self.do_it(then)
    }

    fn do_it(&mut self, then: Then) -> app::Task<Message> {
        match then {
            Then::Go(p) => self.go(p),
            Then::Close => cosmic::iced::exit(),
        }
    }

    fn go(&mut self, file: PathBuf) -> app::Task<Message> {
        let known = self.beside.contains(&file);
        self.file = Some(file.clone());
        self.copied = false;
        self.saving = false;
        self.run += 1;
        let list = if known {
            Task::none()
        } else {
            self.beside = vec![file.clone()];
            let f = file.clone();
            work::app(move || folder::beside(&f), move |all| Message::Beside(file, all))
        };
        let show = self.show();
        Task::batch([list, show, self.name_window()])
    }

    /// Show the file if it has been read, and read what is near.
    fn show(&mut self) -> app::Task<Message> {
        let Some(file) = self.file.clone() else { return Task::none() };
        let mut tasks = Vec::new();
        if let Some(p) = self.near.get(&file) {
            self.editor.show(p.clone());
            self.state = State::Shown;
            self.frame = 0;
            self.paused = false;
            tasks.push(self.tick());
        } else {
            self.state = State::Reading;
        }
        tasks.push(self.read_near());
        Task::batch(tasks)
    }

    /// Read what is wanted soon, and forget what is far away.
    fn read_near(&mut self) -> app::Task<Message> {
        let wanted = self.wanted();
        self.near.retain(|p, _| wanted.contains(p));
        let mut tasks = Vec::new();
        for p in wanted {
            if !self.near.contains_key(&p) && !self.reading.contains(&p) {
                self.reading.push(p.clone());
                let f = p.clone();
                tasks.push(work::app(move || read::open(&f), move |r| Message::Read(p, r)));
            }
        }
        Task::batch(tasks)
    }

    /// This one and the ones beside it.
    fn wanted(&self) -> Vec<PathBuf> {
        let Some(at) = self.at() else { return self.file.iter().cloned().collect() };
        let mut all = vec![self.beside[at].clone()];
        let from = at.saturating_sub(NEAR);
        let to = (at + NEAR).min(self.beside.len() - 1);
        all.extend((from..=to).filter(|i| *i != at).map(|i| self.beside[i].clone()));
        all
    }

    fn step(&mut self, by: isize) -> app::Task<Message> {
        let Some(to) = self.at().and_then(|i| i.checked_add_signed(by)).and_then(|i| self.beside.get(i)) else {
            return Task::none();
        };
        self.wish(Then::Go(to.clone()))
    }

    fn name_window(&mut self) -> app::Task<Message> {
        let program = tr("Bildvisare", "Pictures");
        let title = self.file.as_ref().map_or_else(|| program.to_string(), |f| format!("{} – {program}", name(f)));
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(title, id),
            None => Task::none(),
        }
    }

    // --- animations -----------------------------------------------------------------

    fn moves(&self) -> bool {
        self.shown() && !self.editor.first().frames.is_empty() && !self.editor.edited()
    }

    /// Wait until the next picture of the animation.
    fn tick(&self) -> app::Task<Message> {
        if !self.moves() || self.paused || self.tools {
            return Task::none();
        }
        let wait = self.editor.first().frames[self.frame].1;
        let run = self.run;
        Task::future(async move {
            tokio::time::sleep(wait).await;
            cosmic::Action::App(Message::Tick(run))
        })
    }

    // --- files ----------------------------------------------------------------------

    /// Write the picture, over the old one or beside it.
    fn save(&mut self, copy: bool) -> app::Task<Message> {
        let Some(file) = self.file.clone().filter(|_| self.shown() && !self.saving) else { return Task::none() };
        self.notice = None;
        let image = self.editor.finish();
        let exif = self.editor.exif();
        let writable = save::format(&file).is_some();
        let to = if copy || !writable {
            let folder = file.parent().unwrap_or(Path::new("/"));
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            let ending = file.extension().filter(|_| writable).map_or("png".into(), |e| e.to_string_lossy());
            files::free_name(folder, &format!("{stem} ({})", tr("redigerad", "edited")), &ending)
        } else {
            file.clone()
        };
        self.saving = true;
        let path = to.clone();
        let over = to == file;
        work::app(
            move || save::save(&image, &path, exif.as_ref().map(|e| e.as_slice())),
            move |r| Message::Saved(to, over, r),
        )
    }

    fn choose() -> app::Task<Message> {
        let filter = FileFilter::new(tr("Bilder", "Pictures")).mimetype("image/*");
        let dialog = file_chooser::open::Dialog::new().title(tr("Öppna bild", "Open a picture")).filter(filter);
        Task::future(async move {
            let file = dialog.open_file().await.ok().and_then(|r| r.url().to_file_path().ok());
            cosmic::Action::App(Message::Chosen(file))
        })
    }

    fn throw(&mut self) -> app::Task<Message> {
        let Some(file) = self.file.clone() else { return Task::none() };
        match trash::throw(&file) {
            Ok(t) => {
                self.thrown = Some(t);
                self.notice = None;
                self.near.remove(&file);
                let at = self.at().unwrap_or(0);
                self.beside.retain(|p| *p != file);
                // The next one, or the one before when it was the last.
                if let Some(p) = self.beside.get(at).or(self.beside.last()).cloned() {
                    return self.go(p);
                }
                self.file = None;
                self.state = State::Nothing;
                self.name_window()
            }
            Err(e) => {
                self.notice = Some(format!("{} {e}", tr("Kunde inte lägga i papperskorgen:", "Could not move to the trash:")));
                Task::none()
            }
        }
    }

    // --- what is seen ---------------------------------------------------------------

    fn about(&self) -> Element<'_, Message> {
        let Some(file) = &self.file else { return widget::space::horizontal().width(0).into() };
        let mut lines: Vec<(&'static str, String)> = Vec::new();
        if self.shown() {
            let (w, h) = self.editor.size();
            let mega = f64::from(w) * f64::from(h) / 1e6;
            let mega =
                if mega >= 1.0 { format!("  ·  {} Mpx", ai_shared::words::number(mega, 1)) } else { String::new() };
            lines.push((tr("Mått", "Size"), format!("{w} × {h}{mega}")));
            let first = self.editor.first();
            let kind = if first.frames.is_empty() {
                first.kind.to_string()
            } else {
                format!("{}, {} {}", first.kind, first.frames.len(), tr("bilder", "frames"))
            };
            lines.push((tr("Slag", "Kind"), kind));
        }
        if let Ok(m) = std::fs::metadata(file) {
            lines.push((tr("Storlek", "File size"), size(m.len())));
            let changed = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            if let Some(t) = changed {
                lines.push((tr("Ändrad", "Changed"), date_time(t.as_secs() as i64)));
            }
        }
        if let (true, Some(e)) = (self.shown(), &self.editor.first().exif) {
            lines.extend(read::about(e));
        }
        if let Some(d) = file.parent() {
            let home = files::home();
            let d = d.strip_prefix(&home).map_or_else(|_| d.display().to_string(), |r| format!("~/{}", r.display()));
            lines.push((tr("Mapp", "Folder"), d));
        }
        let mut c = column![text::title4(name(file))].spacing(GAP);
        for (what, value) in lines {
            c = c.push(column![soft(what), text::body(value)].spacing(2));
        }
        c = c.push(button::standard(tr("Visa i filhanteraren", "Show in the file manager")).on_press(Message::Show));
        let card = container(widget::scrollable(c.padding(16).width(Length::Fill))).width(270).class(theme::Container::Card);
        container(card).padding([0, 12, 12, 0]).into()
    }

    fn body(&self) -> Element<'_, Message> {
        match &self.state {
            State::Nothing => empty(
                named("image-x-generic-symbolic", 64),
                tr("Ingen bild är öppen", "No picture is open"),
                tr("Öppna en bild härifrån eller från filhanteraren. Med piltangenterna går du vidare till \
                    nästa bild i samma mapp.",
                   "Open a picture from here or from the file manager. The arrow keys go on to the next \
                    picture in the same folder."),
                Some(button::suggested(tr("Öppna bild", "Open a picture")).on_press(Message::Choose).into()),
            ),
            State::Reading => container(soft(tr("Öppnar…", "Opening…"))).center(Length::Fill).into(),
            State::Failed(why) => {
                empty(named("image-missing-symbolic", 64), tr("Bilden går inte att visa", "The picture cannot be shown"), why.as_str(), None)
            }
            State::Shown => self.editor.picture().map(Message::Edit),
        }
    }
}

impl cosmic::Application for Viewer {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = Option<PathBuf>;
    type Message = Message;
    const APP_ID: &'static str = "lfs.ainative.Viewer";

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(core: app::Core, path: Option<PathBuf>) -> (Self, app::Task<Message>) {
        let mut app = Self {
            core,
            file: None,
            beside: Vec::new(),
            state: State::Nothing,
            editor: Editor::new(Picture::new(image::RgbaImage::new(1, 1), "")),
            near: HashMap::new(),
            reading: Vec::new(),
            tools: false,
            info: false,
            full: false,
            run: 0,
            frame: 0,
            paused: false,
            ask: None,
            saving: false,
            copied: false,
            thrown: None,
            notice: None,
        };
        // The picture goes all the way to the edges.
        app.core.window.content_container = false;
        // A folder: its first picture.
        let path = match path {
            Some(d) if d.is_dir() => folder::inside(&d).into_iter().next(),
            p => p,
        };
        let task = match path {
            Some(p) => app.go(p),
            None => app.name_window(),
        };
        let scale = match app.core.main_window_id() {
            Some(id) => window::scale_factor(id).map(|s| cosmic::Action::App(Message::Scale(s))),
            None => Task::none(),
        };
        (app, Task::batch([task, scale]))
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|event, status, _| match event {
            Event::Window(window::Event::Rescaled(s)) => Some(Message::Scale(s)),
            Event::Window(window::Event::FileDropped(files)) => Some(Message::Chosen(files.first().cloned())),
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) if status == event::Status::Ignored => {
                Some(Message::Key(key, modifiers))
            }
            _ => None,
        })
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Message> {
        self.core.main_window_is(id).then_some(Message::Close)
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        let open = tool(named("folder-open-symbolic", 16), 32.0, tr("Öppna", "Open"), false, Some(Message::Choose));
        let mut all = vec![open];
        if let Some(at) = self.at() {
            let before = (at > 0).then_some(Message::Step(-1));
            let after = (at + 1 < self.beside.len()).then_some(Message::Step(1));
            all.push(tool(named("go-previous-symbolic", 16), 32.0, tr("Föregående", "Previous"), false, before));
            all.push(tool(named("go-next-symbolic", 16), 32.0, tr("Nästa", "Next"), false, after));
            if self.beside.len() > 1 {
                all.push(soft(format!("{} / {}", at + 1, self.beside.len())));
            }
        }
        all
    }

    fn header_center(&self) -> Vec<Element<'_, Message>> {
        let Some(file) = &self.file else { return Vec::new() };
        let changed = if self.shown() && self.editor.changed() { " •" } else { "" };
        vec![container(style::one(text::heading(format!("{}{changed}", name(file))))).max_width(320.0).into()]
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        let small = |icon: &'static str, label: &'static str, on: bool, press: Message| {
            tool(named(icon, 16), 32.0, label, on, Some(press))
        };
        let mut all = Vec::new();
        if self.shown() {
            if self.tools || self.editor.edited() {
                let undo = self.editor.can_undo().then_some(Message::Edit(editor::Message::Undo));
                let redo = self.editor.can_redo().then_some(Message::Edit(editor::Message::Redo));
                all.push(tool(named("edit-undo-symbolic", 16), 32.0, tr("Ångra", "Undo"), false, undo));
                all.push(tool(named("edit-redo-symbolic", 16), 32.0, tr("Gör om", "Redo"), false, redo));
            }
            if self.editor.changed() {
                all.push(small("document-save-as-symbolic", tr("Spara en kopia", "Save a copy"), false, Message::SaveCopy));
                all.push(button::suggested(tr("Spara", "Save")).on_press_maybe((!self.saving).then_some(Message::Save)).into());
            }
            if self.moves() && !self.tools {
                let (icon, label) = if self.paused {
                    ("media-playback-start-symbolic", tr("Spela", "Play"))
                } else {
                    ("media-playback-pause-symbolic", tr("Pausa", "Pause"))
                };
                all.push(small(icon, label, false, Message::Pause));
            }
            all.push(small("edit-symbolic", tr("Redigera", "Edit"), self.tools, Message::Tools));
            let (icon, label) = if self.copied {
                ("object-select-symbolic", tr("Kopierad", "Copied"))
            } else {
                ("edit-copy-symbolic", tr("Kopiera bilden", "Copy the picture"))
            };
            all.push(small(icon, label, false, Message::Copy));
        }
        if self.file.is_some() {
            all.push(small("edit-delete-symbolic", tr("Lägg i papperskorgen", "Move to the trash"), false, Message::Throw));
            all.push(small("help-about-symbolic", tr("Om bilden", "About the picture"), self.info, Message::Info));
        }
        all
    }

    fn dialog(&self) -> Option<Element<'_, Message>> {
        self.ask.as_ref()?;
        let file = self.file.as_deref().map(name).unwrap_or_default();
        let sv = ai_shared::words::sv();
        let question = if sv { format!("Vill du spara ändringarna i ”{file}”?") } else { format!("Save the changes to “{file}”?") };
        Some(
            widget::dialog()
                .title(question)
                .body(tr("Annars går de förlorade.", "Otherwise they are lost."))
                .primary_action(button::suggested(tr("Spara", "Save")).on_press(Message::Keep))
                .secondary_action(button::standard(tr("Avbryt", "Cancel")).on_press(Message::Wait))
                .tertiary_action(button::text(tr("Spara inte", "Do not save")).on_press(Message::Drop))
                .into(),
        )
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        match message {
            Message::Edit(m) => {
                self.copied = false;
                return self.editor.update(m).map(|m| cosmic::Action::App(Message::Edit(m)));
            }
            Message::Key(key, with) => return self.key(&key, with),
            Message::Scale(s) => self.editor.view.scale = s,
            Message::Beside(file, all) => {
                if Some(&file) == self.file.as_ref() {
                    self.beside = all;
                    return self.read_near();
                }
            }
            Message::Read(file, result) => {
                self.reading.retain(|p| *p != file);
                let this = Some(&file) == self.file.as_ref();
                match result {
                    Ok(p) => {
                        if this || self.wanted().contains(&file) {
                            self.near.insert(file, p);
                        }
                        if this && matches!(self.state, State::Reading) {
                            return self.show();
                        }
                    }
                    Err(e) if this => self.state = State::Failed(e),
                    // It is said when somebody gets there.
                    Err(_) => {}
                }
            }
            Message::Tick(run) => {
                if run == self.run && self.moves() && !self.paused && !self.tools {
                    let frames = &self.editor.first().frames;
                    self.frame = (self.frame + 1) % frames.len();
                    let image: Arc<image::RgbaImage> = frames[self.frame].0.clone();
                    self.editor.frame(image);
                    return self.tick();
                }
            }
            Message::Pause => {
                self.paused = !self.paused;
                self.run += 1;
                return self.tick();
            }
            Message::Step(by) => return self.step(by),
            Message::First => {
                if let Some(p) = self.beside.first().cloned() {
                    return self.wish(Then::Go(p));
                }
            }
            Message::Last => {
                if let Some(p) = self.beside.last().cloned() {
                    return self.wish(Then::Go(p));
                }
            }
            Message::Tools => {
                if self.shown() {
                    self.tools = !self.tools;
                    self.run += 1;
                    let leave = if self.tools { Task::none() } else { self.look() };
                    return Task::batch([leave, self.tick()]);
                }
            }
            Message::Info => self.info = !self.info,
            Message::Full => {
                self.full = !self.full;
                self.core.window.show_headerbar = !self.full;
                if let Some(id) = self.core.main_window_id() {
                    let mode = if self.full { window::Mode::Fullscreen } else { window::Mode::Windowed };
                    return window::set_mode(id, mode);
                }
            }
            Message::Choose => return Self::choose(),
            Message::Chosen(Some(p)) => return self.wish(Then::Go(p)),
            Message::Chosen(None) => {}
            Message::Copy => {
                if self.shown() {
                    let image = self.editor.finish();
                    return work::app(
                        move || save::png(&image).and_then(|data| clip::copy(&clip::png(data))),
                        Message::Copied,
                    );
                }
            }
            Message::Copied(Ok(())) => self.copied = true,
            Message::Copied(Err(e)) => {
                self.notice = Some(format!("{} {e}", tr("Kunde inte kopiera:", "Could not copy:")));
            }
            Message::Save => {
                if self.editor.changed() {
                    return self.save(false);
                }
            }
            Message::SaveCopy => return self.save(true),
            Message::Saved(to, over, result) => {
                self.saving = false;
                let then = self.ask.take();
                match result {
                    Ok(()) => {
                        self.near.remove(&to);
                        self.editor.was_saved();
                        if let Some(then) = then {
                            return self.do_it(then);
                        }
                        if !over {
                            // Go on with the copy, so that the next save goes there too.
                            self.beside.clear();
                            return self.go(to);
                        }
                    }
                    Err(e) => {
                        self.notice = Some(format!("{} {e}", tr("Kunde inte spara:", "Could not save:")));
                    }
                }
            }
            Message::Throw => return self.throw(),
            Message::Back => {
                if let Some(t) = self.thrown.take() {
                    match trash::back(&t) {
                        Ok(()) => {
                            self.beside.clear();
                            return self.wish(Then::Go(t.from));
                        }
                        Err(e) => {
                            self.notice =
                                Some(format!("{} {e}", tr("Kunde inte lägga tillbaka bilden:", "Could not put it back:")));
                        }
                    }
                }
            }
            Message::Show => {
                if let Some(d) = self.file.as_deref().and_then(Path::parent)
                    && let Err(e) = outside::open(d)
                {
                    self.notice = Some(e);
                }
            }
            Message::Close => return self.wish(Then::Close),
            Message::Keep => return self.save(false),
            Message::Drop => {
                if let Some(then) = self.ask.take() {
                    return self.do_it(then);
                }
            }
            Message::Wait => self.ask = None,
            Message::CloseNotice => {
                self.notice = None;
                self.thrown = None;
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        if self.full {
            return self.body();
        }
        style::page(self.page(), self.core.window.is_maximized || self.core.window.sharp_corners)
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        // Nothing but the picture when it fills the screen.
        self.full.then_some(cosmic::iced::theme::Style {
            background_color: cosmic::iced::Color::BLACK,
            text_color: cosmic::iced::Color::WHITE,
            icon_color: cosmic::iced::Color::WHITE,
        })
    }
}

impl Viewer {
    fn page(&self) -> Element<'_, Message> {
        let mut page = column![].spacing(8);
        if let Some(n) = &self.notice {
            page = page.push(container(notice(n, Message::CloseNotice)).padding([0, 12]));
        }
        if let Some(t) = &self.thrown {
            let bar = row![
                named("edit-delete-symbolic", 16),
                style::one(text::body(format!("{} {}", name(&t.from), tr("ligger i papperskorgen", "is in the trash"))))
                    .width(Length::Fill),
                button::text(tr("Ångra", "Undo")).on_press(Message::Back),
                button::text(tr("Stäng", "Close")).on_press(Message::CloseNotice),
            ]
            .spacing(GAP)
            .align_y(Alignment::Center);
            page = page.push(container(container(bar).padding([6, 12]).class(theme::Container::Card)).padding([0, 12]));
        }
        page = page.push(container(self.body()).width(Length::Fill).height(Length::Fill));
        if self.tools && self.shown() {
            let tools = container(self.editor.tools().map(Message::Edit)).padding([4, 14, 10, 14]).class(theme::Container::Card);
            page = page.push(container(tools).center_x(Length::Fill).padding([0, 12, 12, 12]));
        }
        if let Some(n) = &self.editor.notice {
            page = page.push(soft(n.as_str()));
        }
        if self.info {
            return row![page.width(Length::Fill), self.about()].spacing(12).into();
        }
        page.into()
    }

    /// Put the tool away.
    fn look(&mut self) -> app::Task<Message> {
        let tool = self.editor.tool;
        self.editor
            .update(editor::Message::Tool(tool))
            .map(|m| cosmic::Action::App(Message::Edit(m)))
    }

    fn key(&mut self, key: &Key, with: keyboard::Modifiers) -> app::Task<Message> {
        if self.ask.is_some() {
            return match key {
                Key::Named(Named::Escape) => self.update(Message::Wait),
                Key::Named(Named::Enter) => self.update(Message::Keep),
                _ => Task::none(),
            };
        }
        // The last thing that was done was to throw a picture away.
        if self.thrown.is_some()
            && !self.editor.can_undo()
            && matches!(key, Key::Character(c) if with.control() && c.eq_ignore_ascii_case("z"))
        {
            return self.update(Message::Back);
        }
        if self.shown()
            && let Some(m) = self.editor.key(key, with)
        {
            return self.update(Message::Edit(m));
        }
        let what = match key {
            Key::Named(Named::ArrowRight | Named::PageDown) => Message::Step(1),
            Key::Named(Named::ArrowLeft | Named::PageUp) => Message::Step(-1),
            Key::Character(c) if c == " " && self.moves() => Message::Pause,
            Key::Character(c) if c == " " => Message::Step(1),
            Key::Named(Named::Home) => Message::First,
            Key::Named(Named::End) => Message::Last,
            Key::Named(Named::F11) => Message::Full,
            Key::Named(Named::Delete) => Message::Throw,
            Key::Named(Named::Escape) if self.full => Message::Full,
            Key::Named(Named::Escape) if self.tools => Message::Tools,
            Key::Character(c) if with.control() => match (c.to_lowercase().as_str(), with.shift()) {
                ("s", false) => Message::Save,
                ("s", true) => Message::SaveCopy,
                ("c", _) => Message::Copy,
                ("o", _) => Message::Choose,
                ("q" | "w", _) => Message::Close,
                _ => return Task::none(),
            },
            Key::Character(c) if !with.alt() && !with.logo() => match c.as_str() {
                "f" => Message::Full,
                "e" => Message::Tools,
                "i" => Message::Info,
                _ => return Task::none(),
            },
            _ => return Task::none(),
        };
        self.update(what)
    }
}
