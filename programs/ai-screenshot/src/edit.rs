//! The window where the screenshot is worked on.

use std::path::{Path, PathBuf};

use ai_picture::{
    editor::{self, Editor},
    read::Picture,
    save,
};
use ai_shared::{
    clip, outside,
    style::{self, GAP, named, notice, one, tool},
    words::tr,
    work,
};
use cosmic::{
    Application as _, ApplicationExt, Element, Task, app,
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

use crate::keep;

/// Room around the picture for the header and the tools.
const AROUND: (f32, f32) = (80.0, 190.0);

pub fn run(file: &Path) {
    let picture = match keep::take_over(file) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ai-screenshot: {e}");
            std::process::exit(1);
        }
    };
    // As large as the picture needs, but not larger than most screens.
    let (w, h) = picture.size();
    let size = cosmic::iced::Size::new(
        (w as f32 + AROUND.0).clamp(760.0, 1240.0),
        (h as f32 + AROUND.1).clamp(480.0, 820.0),
    );
    let settings = cosmic::app::Settings::default()
        .size(size)
        .size_limits(cosmic::iced::Limits::NONE.min_width(480.0).min_height(360.0))
        .exit_on_close(false);
    if let Err(e) = cosmic::app::run::<Edit>(settings, picture) {
        eprintln!("ai-screenshot: {e}");
        std::process::exit(1);
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Edit(editor::Message),
    Key(Key, keyboard::Modifiers),
    Scale(f32),
    Copy,
    Copied(Result<(), String>),
    Save,
    SaveAs,
    To(Option<PathBuf>),
    Saved(PathBuf, Result<(), String>),
    Show,
    View,
    New,
    Close,
    Drop,
    Wait,
    CloseNotice,
}

pub struct Edit {
    core: app::Core,
    editor: Editor,
    /// It has been copied or saved, as it is now.
    kept: bool,
    copied: bool,
    saved: Option<PathBuf>,
    working: bool,
    ask: bool,
    notice: Option<String>,
}

impl Edit {
    fn save(&mut self, to: PathBuf) -> app::Task<Message> {
        if self.working {
            return Task::none();
        }
        self.working = true;
        self.notice = None;
        let image = self.editor.finish();
        let path = to.clone();
        work::app(move || save::save(&image, &path, None), move |r| Message::Saved(to, r))
    }

    fn key(&mut self, key: &Key, with: keyboard::Modifiers) -> app::Task<Message> {
        if self.ask {
            return match key {
                Key::Named(Named::Escape) => self.update(Message::Wait),
                _ => Task::none(),
            };
        }
        if let Some(m) = self.editor.key(key, with) {
            return self.update(Message::Edit(m));
        }
        let what = match key {
            Key::Named(Named::Escape) => Message::Close,
            Key::Character(c) if with.control() => match (c.to_lowercase().as_str(), with.shift()) {
                ("s", false) => Message::Save,
                ("s", true) => Message::SaveAs,
                ("c", _) => Message::Copy,
                ("n", _) => Message::New,
                ("q" | "w", _) => Message::Close,
                _ => return Task::none(),
            },
            _ => return Task::none(),
        };
        self.update(what)
    }

    fn page(&self) -> Element<'_, Message> {
        let mut page = column![].spacing(8);
        if let Some(n) = self.notice.as_ref().or(self.editor.notice.as_ref()) {
            page = page.push(container(notice(n, Message::CloseNotice)).padding([0, 12]));
        }
        if let Some(p) = &self.saved {
            let folder = p.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            let bar = row![
                named("object-select-symbolic", 16),
                one(text::body(format!("{} {folder} / {name}", tr("Sparad i", "Saved in")))).width(Length::Fill),
                button::text(tr("Visa mappen", "Show the folder")).on_press(Message::Show),
                button::text(tr("Öppna", "Open")).on_press(Message::View),
            ]
            .spacing(GAP)
            .align_y(Alignment::Center);
            page = page.push(container(container(bar).padding([6, 12]).class(theme::Container::Card)).padding([0, 12]));
        }
        let picture = self.editor.picture().map(Message::Edit);
        page = page.push(container(picture).padding([0, 12]).width(Length::Fill).height(Length::Fill));
        let tools = container(self.editor.tools().map(Message::Edit)).padding([4, 14, 10, 14]).class(theme::Container::Card);
        page.push(container(tools).center_x(Length::Fill).padding([0, 12, 12, 12])).into()
    }
}

impl cosmic::Application for Edit {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = Picture;
    type Message = Message;
    const APP_ID: &'static str = "lfs.ainative.Screenshot";

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(core: app::Core, picture: Picture) -> (Self, app::Task<Message>) {
        let mut app = Self {
            core,
            editor: Editor::new(picture),
            kept: false,
            copied: false,
            saved: None,
            working: false,
            ask: false,
            notice: None,
        };
        app.core.window.content_container = false;
        let Some(id) = app.core.main_window_id() else { return (app, Task::none()) };
        let title = app.set_window_title(tr("Skärmbild", "Screenshot").into(), id);
        let scale = window::scale_factor(id).map(|s| cosmic::Action::App(Message::Scale(s)));
        (app, Task::batch([title, scale]))
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|event, status, _| match event {
            Event::Window(window::Event::Rescaled(s)) => Some(Message::Scale(s)),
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
        let undo = self.editor.can_undo().then_some(Message::Edit(editor::Message::Undo));
        let redo = self.editor.can_redo().then_some(Message::Edit(editor::Message::Redo));
        vec![
            tool(named("list-add-symbolic", 16), 32.0, tr("Ny skärmbild", "New screenshot"), false, Some(Message::New)),
            tool(named("edit-undo-symbolic", 16), 32.0, tr("Ångra", "Undo"), false, undo),
            tool(named("edit-redo-symbolic", 16), 32.0, tr("Gör om", "Redo"), false, redo),
        ]
    }

    fn header_center(&self) -> Vec<Element<'_, Message>> {
        vec![text::heading(tr("Skärmbild", "Screenshot")).into()]
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        let copy = if self.copied { tr("Kopierad", "Copied") } else { tr("Kopiera", "Copy") };
        let press = |m| (!self.working).then_some(m);
        vec![
            tool(named("document-save-as-symbolic", 16), 32.0, tr("Spara som…", "Save as…"), false, press(Message::SaveAs)),
            button::standard(tr("Spara", "Save")).on_press_maybe(press(Message::Save)).into(),
            button::suggested(copy).on_press_maybe(press(Message::Copy)).into(),
        ]
    }

    fn dialog(&self) -> Option<Element<'_, Message>> {
        self.ask.then(|| {
            widget::dialog()
                .title(tr("Släng skärmbilden?", "Throw the screenshot away?"))
                .body(tr("Du har ändrat i den, men varken kopierat eller sparat den.",
                         "You have changed it, but neither copied nor saved it."))
                .primary_action(button::destructive(tr("Släng", "Throw away")).on_press(Message::Drop))
                .secondary_action(button::standard(tr("Avbryt", "Cancel")).on_press(Message::Wait))
                .into()
        })
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        match message {
            Message::Edit(m) => {
                let was = self.editor.image().clone();
                let task = self.editor.update(m).map(|m| cosmic::Action::App(Message::Edit(m)));
                if !std::sync::Arc::ptr_eq(&was, self.editor.image()) {
                    (self.kept, self.copied) = (false, false);
                    self.saved = None;
                }
                return task;
            }
            Message::Key(key, with) => return self.key(&key, with),
            Message::Scale(s) => self.editor.view.scale = s,
            Message::Copy => {
                self.working = true;
                self.notice = None;
                let image = self.editor.finish();
                return work::app(
                    move || save::png(&image).and_then(|data| clip::copy(&clip::png(data))),
                    Message::Copied,
                );
            }
            Message::Copied(r) => {
                self.working = false;
                match r {
                    Ok(()) => (self.kept, self.copied) = (true, true),
                    Err(e) => self.notice = Some(format!("{} {e}", tr("Kunde inte kopiera:", "Could not copy:"))),
                }
            }
            Message::Save => return self.save(keep::new_file()),
            Message::SaveAs => {
                let name = keep::new_file().file_name().unwrap_or_default().to_string_lossy().into_owned();
                let dialog = file_chooser::save::Dialog::new()
                    .title(tr("Spara skärmbilden", "Save the screenshot").to_string())
                    .file_name(name)
                    .filter(FileFilter::new(tr("Bilder", "Pictures")).mimetype("image/png").mimetype("image/jpeg").mimetype("image/webp"));
                return Task::future(async move {
                    let to = dialog.save_file().await.ok().and_then(|r| r.url()?.to_file_path().ok());
                    cosmic::Action::App(Message::To(to))
                });
            }
            Message::To(Some(mut p)) => {
                if p.extension().is_none() {
                    p.set_extension("png");
                }
                return self.save(p);
            }
            Message::To(None) => {}
            Message::Saved(p, r) => {
                self.working = false;
                match r {
                    Ok(()) => {
                        self.kept = true;
                        self.saved = Some(p);
                    }
                    Err(e) => self.notice = Some(format!("{} {e}", tr("Kunde inte spara:", "Could not save:"))),
                }
            }
            Message::Show => {
                if let Some(d) = self.saved.as_deref().and_then(Path::parent) {
                    self.notice = outside::open(d).err();
                }
            }
            Message::View => {
                if let Some(p) = &self.saved {
                    self.notice = outside::open(p).err();
                }
            }
            Message::New => {
                let me = std::env::current_exe().unwrap_or_else(|_| "ai-screenshot".into());
                if let Err(e) = outside::start(&[me.into_os_string()]) {
                    self.notice = Some(e);
                }
            }
            Message::Close => {
                if self.editor.changed() && !self.kept {
                    self.ask = true;
                } else {
                    return cosmic::iced::exit();
                }
            }
            Message::Drop => return cosmic::iced::exit(),
            Message::Wait => self.ask = false,
            Message::CloseNotice => {
                self.notice = None;
                self.editor.notice = None;
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        style::page(self.page(), self.core.window.is_maximized || self.core.window.sharp_corners)
    }
}
