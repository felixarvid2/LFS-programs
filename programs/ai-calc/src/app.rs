//! The window: a field, the answer as one writes, what was calculated
//! before, and a page where one amount is shown in every unit.

use std::{path::PathBuf, time::Duration};

use ai_shared::{
    clip, files,
    style::{self, GAP, card, chip, lit, named, notice, one, soft, tool},
    words::{sv, tr},
    work::app as apart,
};
use cosmic::{
    ApplicationExt, Element, Task, app,
    iced::{Alignment, Event, Length, Subscription, event, widget::{column, row, scrollable}, window},
    theme,
    widget::{self, button, container, flex_row, segmented_button, segmented_control, space, text, text_input},
};

use crate::{
    engine::{Answer, Engine, Problem},
    rates::{self, Saved},
    units::{Kind, Unit},
};

const FIELD: &str = "field";
const AMOUNT: &str = "amount";
const PAST: &str = "past";
/// So many calculations are kept.
const KEPT: usize = 100;

#[derive(Debug, Clone)]
pub enum Message {
    Input(String),
    Key(&'static str),
    Back,
    Equals,
    Reuse(usize),
    Copy(String),
    Copied(Result<(), String>),
    Forget,
    View(segmented_button::Entity),
    Kind(Kind),
    Amount(String),
    From(usize),
    Rates(Result<Saved, String>),
    CloseNotice,
    /// The window is there, and can be written in.
    Ready,
}

/// After an answer: "+ 5" goes on with it, "5" begins anew.
fn begins(new: &str) -> bool {
    new.starts_with(|c: char| c.is_ascii_digit() || c == '(')
}

pub struct Calc {
    core: app::Core,
    view: segmented_button::SingleSelectModel,
    saved: Saved,
    fetching: bool,
    input: String,
    answer: Result<Answer, Problem>,
    /// The field holds an answer: a number written now begins a new calculation.
    fresh: bool,
    /// What was written and what it became, the newest last.
    past: Vec<(String, String)>,
    kind: Kind,
    amount: String,
    units: Vec<Unit>,
    names: Vec<String>,
    from: usize,
    /// The amount in each of the units.
    all: Vec<Option<Answer>>,
    /// Just copied: shown for a moment on the button.
    copied: bool,
    notice: Option<String>,
}

fn past_file() -> PathBuf {
    files::state_dir().join("ai-calc/history.json")
}

impl Calc {
    fn engine(&self) -> Engine {
        Engine::new(sv(), self.saved.rates.clone(), Duration::from_millis(400))
    }

    fn converts(&self) -> bool {
        self.view.active_data::<bool>().copied().unwrap_or(false)
    }

    /// Fetch the rates if they are old and an amount of money is on show.
    fn refresh(&mut self) -> app::Task<Message> {
        if self.fetching || !self.saved.old() {
            return Task::none();
        }
        self.fetching = true;
        apart(rates::fetch, Message::Rates)
    }

    fn calculate(&mut self) -> app::Task<Message> {
        self.answer = self.engine().answer(&self.input);
        match &self.answer {
            Err(Problem::NoRates) | Ok(Answer { money: true, .. }) => self.refresh(),
            _ => Task::none(),
        }
    }

    fn choose(&mut self, kind: Kind) {
        self.kind = kind;
        self.units = kind.units(&self.saved.rates);
        self.names = self.units.iter().map(|(_, n)| n.clone()).collect();
        self.from = 0;
    }

    fn convert(&mut self) -> app::Task<Message> {
        let engine = self.engine();
        let amount = if self.amount.trim().is_empty() { "1" } else { self.amount.trim() };
        let from = &self.units[self.from].0;
        self.all = self
            .units
            .iter()
            .enumerate()
            .map(|(i, (to, _))| {
                (i != self.from).then(|| engine.answer(&format!("({amount}) {from} to {to}")).ok()).flatten()
            })
            .collect();
        if self.kind == Kind::Money { self.refresh() } else { Task::none() }
    }

    fn focus(&self) -> app::Task<Message> {
        let id = widget::Id::new(if self.converts() { AMOUNT } else { FIELD });
        Task::batch([text_input::focus(id.clone()), text_input::move_cursor_to_end(id)])
    }

    fn to_newest() -> app::Task<Message> {
        scrollable::snap_to(widget::Id::new(PAST), scrollable::RelativeOffset { x: Some(0.0), y: Some(1.0) })
    }

    fn rates_line(&self) -> String {
        if self.fetching {
            return tr("Hämtar växelkurser…", "Fetching exchange rates…").into();
        }
        if self.saved.rates.is_empty() {
            return tr("Växelkurserna gick inte att hämta", "Could not fetch the exchange rates").into();
        }
        format!("{} {}", tr("Europeiska centralbankens kurser", "The European Central Bank's rates"), self.saved.day)
    }

    fn calculator(&self) -> Element<'_, Message> {
        let mut past = column![].spacing(2).padding([0, 4]);
        for (i, (what, became)) in self.past.iter().enumerate() {
            let line = row![
                one(text::body(what.as_str())).width(Length::Fill),
                lit(one(text::body(became.as_str()))),
            ]
            .spacing(GAP)
            .align_y(Alignment::Center);
            past = past.push(style::line_button(line, false, Message::Reuse(i)));
        }
        let before: Element<'_, Message> = if self.past.is_empty() {
            let examples = if sv() {
                "5 mil i km  ·  20 dollar  ·  3 dl i msk\n1 299 kr - 30 %  ·  90 km/h i m/s"
            } else {
                "5 miles in km  ·  20 dollars  ·  3 cups in dl\n1299 - 30%  ·  90 km/h in m/s"
            };
            container(
                column![
                    text::heading(tr("Skriv som du tänker", "Write as you think")),
                    soft(examples),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .center(Length::Fill)
            .into()
        } else {
            // At the bottom, next to the field.
            container(widget::scrollable(past).id(widget::Id::new(PAST))).align_bottom(Length::Fill).into()
        };

        let field = text_input(tr("Skriv en beräkning", "Write a calculation"), &self.input)
            .id(widget::Id::new(FIELD))
            .size(20)
            .on_input(Message::Input)
            .on_submit(|_| Message::Equals)
            .width(Length::Fill);
        let (answer, below): (Element<'_, Message>, String) = match &self.answer {
            Ok(a) => (
                one(text::title3(a.text.as_str())).into(),
                if a.money { self.rates_line() } else { String::new() },
            ),
            Err(Problem::Wrong(why)) => (text::body(why.as_str()).into(), String::new()),
            Err(Problem::TooLong) => {
                (text::body(tr("Det tar för lång tid att räkna ut", "It takes too long to calculate")).into(), String::new())
            }
            Err(Problem::NoRates) => (text::body(self.rates_line()).into(), String::new()),
            Err(Problem::Nothing) => (text::title3(" ").into(), String::new()),
        };
        let copy = self.answer.as_ref().ok().map(|a| Message::Copy(a.plain.clone()));
        let (icon, label) = if self.copied {
            ("object-select-symbolic", tr("Kopierat", "Copied"))
        } else {
            ("edit-copy-symbolic", tr("Kopiera svaret", "Copy the answer"))
        };
        let shown = row![column![answer, soft(below)].spacing(2).width(Length::Fill)]
            .push_maybe(copy.map(|c| tool(named(icon, 16), 36.0, label, false, Some(c))))
            .height(48)
            .align_y(Alignment::Center);
        let top = card(column![field, shown].spacing(10));

        column![before, top, self.keys()].spacing(GAP).into()
    }

    fn keys(&self) -> Element<'_, Message> {
        let comma = tr(",", ".");
        let keys = [
            ["7", "8", "9", "÷", "⌫"],
            ["4", "5", "6", "×", "%"],
            ["1", "2", "3", "−", "("],
            ["0", comma, "=", "+", ")"],
        ];
        let mut all = column![].spacing(6);
        for line in keys {
            let mut r = row![].spacing(6);
            for k in line {
                let press = match k {
                    "⌫" => Message::Back,
                    "=" => Message::Equals,
                    k => Message::Key(k),
                };
                let digit = k.chars().all(|c| c.is_ascii_digit()) || k == comma;
                let inside: Element<'_, Message> = match k {
                    "⌫" => named("edit-clear-symbolic", 18).into(),
                    _ => text::title4(k).into(),
                };
                let class = match k {
                    "=" => theme::Button::Suggested,
                    _ if digit => theme::Button::Standard,
                    _ => theme::Button::Text,
                };
                r = r.push(
                    button::custom(container(inside).center(Length::Fill))
                        .width(Length::Fill)
                        .height(46)
                        .padding(0)
                        .class(class)
                        .on_press(press),
                );
            }
            all = all.push(r);
        }
        all.into()
    }

    fn converter(&self) -> Element<'_, Message> {
        let kinds = Kind::ALL.into_iter().map(|k| chip(k.title(), k == self.kind, Message::Kind(k))).collect();
        let kinds = flex_row(kinds).column_spacing(6).row_spacing(6);
        let field = text_input("1", &self.amount)
            .id(widget::Id::new(AMOUNT))
            .size(20)
            .on_input(Message::Amount)
            .width(Length::FillPortion(2));
        let from = widget::dropdown(&self.names, Some(self.from), Message::From).width(Length::FillPortion(3));
        let mut list = widget::list_column();
        for (i, (a, (_, name))) in self.all.iter().zip(&self.units).enumerate() {
            if i == self.from {
                continue;
            }
            let Some(a) = a else { continue };
            let line = row![
                one(text::body(name.as_str())).width(Length::Fill),
                lit(one(text::heading(a.text.as_str()))),
            ]
            .spacing(GAP)
            .align_y(Alignment::Center);
            list = list.add(style::line_button(line, false, Message::Copy(a.plain.clone())));
        }
        let mut page = column![kinds, card(row![field, from].spacing(GAP).align_y(Alignment::Center))].spacing(GAP);
        if self.all.iter().any(Option::is_some) {
            page = page.push(list);
        }
        let below = if self.kind == Kind::Money {
            self.rates_line()
        } else {
            tr("Tryck på ett svar för att kopiera det.", "Press an answer to copy it.").into()
        };
        page = page.push(soft(below));
        widget::scrollable(page.padding([0, 12, 12, 0])).height(Length::Fill).into()
    }
}

impl cosmic::Application for Calc {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = bool;
    type Message = Message;
    const APP_ID: &'static str = "lfs.ainative.Calc";

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(core: app::Core, convert: bool) -> (Self, app::Task<Message>) {
        let mut view = segmented_button::Model::builder()
            .insert(|b| b.text(tr("Räkna", "Calculate")).data(false))
            .insert(|b| b.text(tr("Omvandla", "Convert")).data(true))
            .build();
        view.activate_position(u16::from(convert));
        let mut app = Self {
            core,
            view,
            saved: rates::saved(),
            fetching: false,
            input: String::new(),
            answer: Err(Problem::Nothing),
            fresh: false,
            past: files::load(&past_file()),
            kind: Kind::Money,
            amount: String::new(),
            units: Vec::new(),
            names: Vec::new(),
            from: 0,
            all: Vec::new(),
            copied: false,
            notice: None,
        };
        app.choose(if convert { Kind::Money } else { Kind::Length });
        let title = match app.core.main_window_id() {
            Some(id) => app.set_window_title(tr("Miniräknare", "Calculator").into(), id),
            None => Task::none(),
        };
        let all = app.convert();
        (app, Task::batch([title, all]))
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|event, _, _| {
            matches!(event, Event::Window(window::Event::Opened { .. })).then_some(Message::Ready)
        })
    }

    fn header_center(&self) -> Vec<Element<'_, Message>> {
        vec![
            container(segmented_control::horizontal(&self.view).on_activate(Message::View))
                .max_width(240.0)
                .into(),
        ]
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        if self.converts() || self.past.is_empty() {
            return Vec::new();
        }
        vec![tool(named("edit-delete-symbolic", 16), 32.0, tr("Glöm det som räknats", "Forget what was calculated"), false,
                  Some(Message::Forget))]
    }

    fn on_escape(&mut self) -> app::Task<Message> {
        self.input.clear();
        self.amount.clear();
        let all = self.convert();
        let clear = self.calculate();
        Task::batch([all, clear, self.focus()])
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        self.copied = false;
        match message {
            Message::Input(s) => {
                self.input = match s.strip_prefix(self.input.as_str()) {
                    Some(new) if self.fresh && begins(new) => new.to_string(),
                    _ => s,
                };
                self.fresh = false;
                return self.calculate();
            }
            Message::Key(k) => {
                if self.fresh && begins(k) {
                    self.input.clear();
                }
                self.fresh = false;
                self.input.push_str(k);
                let done = self.calculate();
                return Task::batch([done, self.focus()]);
            }
            Message::Back => {
                self.input.pop();
                self.fresh = false;
                let done = self.calculate();
                return Task::batch([done, self.focus()]);
            }
            Message::Equals => {
                if let Ok(a) = &self.answer {
                    let entry = (self.input.trim().to_string(), a.text.clone());
                    if self.past.last() != Some(&entry) {
                        self.past.push(entry);
                    }
                    let extra = self.past.len().saturating_sub(KEPT);
                    self.past.drain(..extra);
                    self.input = a.plain.clone();
                    self.fresh = true;
                    self.answer = Err(Problem::Nothing);
                    if let Err(e) = files::save(&past_file(), &self.past) {
                        self.notice = Some(e.to_string());
                    }
                    return Task::batch([Self::to_newest(), self.focus()]);
                }
            }
            Message::Reuse(i) => {
                if let Some((what, _)) = self.past.get(i) {
                    self.input = what.clone();
                    self.fresh = false;
                    let done = self.calculate();
                    return Task::batch([done, self.focus()]);
                }
            }
            Message::Copy(s) => {
                return apart(move || clip::copy(&clip::text(&s)), Message::Copied);
            }
            Message::Copied(Ok(())) => self.copied = true,
            Message::Copied(Err(e)) => {
                self.notice = Some(format!("{} {e}", tr("Kunde inte kopiera:", "Could not copy:")));
            }
            Message::Forget => {
                self.past.clear();
                let _ = std::fs::remove_file(past_file());
            }
            Message::View(id) => {
                self.view.activate(id);
                let all = self.convert();
                return Task::batch([all, self.focus(), Self::to_newest()]);
            }
            Message::Kind(k) => {
                self.choose(k);
                return self.convert();
            }
            Message::Amount(s) => {
                self.amount = s;
                return self.convert();
            }
            Message::From(i) => {
                self.from = i;
                return self.convert();
            }
            Message::Rates(r) => {
                self.fetching = false;
                match r {
                    Ok(s) => self.saved = s,
                    // The old ones are still there, with their day beside them.
                    Err(_) => self.saved.tried = ai_shared::words::now(),
                }
                if self.kind == Kind::Money {
                    let from = self.units[self.from].0.clone();
                    self.choose(Kind::Money);
                    self.from = self.units.iter().position(|(c, _)| *c == from).unwrap_or(0);
                    let _ = self.convert();
                }
                return self.calculate();
            }
            Message::CloseNotice => self.notice = None,
            Message::Ready => return Task::batch([self.focus(), Self::to_newest()]),
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let page = if self.converts() { self.converter() } else { self.calculator() };
        let mut all = column![].spacing(GAP);
        if let Some(n) = &self.notice {
            all = all.push(notice(n, Message::CloseNotice));
        }
        container(all.push(page).push(space::vertical().height(0))).padding([4, 12, 12, 12]).height(Length::Fill).into()
    }
}
