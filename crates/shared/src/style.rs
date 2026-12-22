//! What the pages are built of: cards, buttons, small text and icons, the
//! same as in the App Store (ai-store) and the System Panel (ai-monitor).

use std::borrow::Cow;

use cosmic::{
    Element,
    iced::{
        Alignment, Background, Border, Color, Length,
        core::text::{Ellipsize, EllipsizeHeightLimit, Wrapping},
        widget::row,
    },
    theme,
    widget::{self, button, column, container, icon, space, text},
};

pub const GAP: f32 = 12.0;
pub const CORNER: f32 = 14.0;

/// What a program's messages must be able to do.
pub trait Msg: Clone + 'static {}
impl<T: Clone + 'static> Msg for T {}

pub fn dark() -> bool {
    theme::active().cosmic().is_dark
}

pub fn accent() -> Color {
    theme::active().cosmic().accent_color().into()
}

// --- text -------------------------------------------------------------------------

fn soft_style(t: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    let mut color: Color = t.cosmic().on_bg_component_color().into();
    color.a *= 0.72;
    cosmic::iced::widget::text::Style { color: Some(color), ..Default::default() }
}

fn accent_style(t: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style { color: Some(t.cosmic().accent_text_color().into()), ..Default::default() }
}

pub fn soft<'a, M: Msg>(s: impl Into<Cow<'a, str>> + 'a) -> Element<'a, M> {
    text::caption(s).class(theme::Text::Custom(soft_style)).into()
}

/// On one line, with three dots where it is cut.
pub fn one<'a>(t: widget::Text<'a, cosmic::Theme>) -> widget::Text<'a, cosmic::Theme> {
    t.wrapping(Wrapping::None).ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
}

pub fn soft_one<'a, M: Msg>(s: impl Into<Cow<'a, str>> + 'a) -> Element<'a, M> {
    one(text::caption(s).class(theme::Text::Custom(soft_style))).into()
}

/// In the accent colour, for what is on or playing.
pub fn lit<'a>(t: widget::Text<'a, cosmic::Theme>) -> widget::Text<'a, cosmic::Theme> {
    t.class(theme::Text::Custom(accent_style))
}

// --- surfaces ---------------------------------------------------------------------

/// One colour on the inside, for bars, dots and swatches.
pub fn filled(c: Color, radius: f32) -> theme::Container<'static> {
    theme::Container::custom(move |_| container::Style {
        background: Some(Background::Color(c)),
        border: Border { radius: radius.into(), ..Default::default() },
        ..Default::default()
    })
}

pub fn card<'a, M: Msg>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content).padding(16).width(Length::Fill).class(theme::Container::Card).into()
}

/// The whole window below the header, from edge to edge, for a program that
/// has turned off libcosmic's own container with its margins.
/// `sharp` is when the window has no round corners.
pub fn page<'a, M: Msg>(content: impl Into<Element<'a, M>>, sharp: bool) -> Element<'a, M> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .class(theme::Container::custom(move |t| {
            let c = t.cosmic();
            let [_, _, right, left] = c.radius_s().map(|r| if r < 4.0 { r } else { r + 4.0 });
            let corners = if sharp { [0.0; 4] } else { [0.0, 0.0, right, left] };
            container::Style {
                background: Some(Background::Color(c.background(t.transparent).base.into())),
                text_color: Some(c.on_bg_color().into()),
                icon_color: Some(c.on_bg_color().into()),
                border: Border { radius: corners.into(), ..Default::default() },
                ..Default::default()
            }
        }))
        .into()
}

/// A quiet place where a picture is missing or not there yet.
pub fn hollow<'a, M: Msg>(content: impl Into<Element<'a, M>>, width: f32, height: f32, round: f32) -> Element<'a, M> {
    container(content)
        .center_x(width)
        .center_y(height)
        .class(theme::Container::custom(move |t| {
            let mut c: Color = t.cosmic().on_bg_component_color().into();
            c.a = 0.07;
            container::Style {
                background: Some(Background::Color(c)),
                border: Border { radius: round.into(), ..Default::default() },
                ..Default::default()
            }
        }))
        .into()
}

// --- buttons ----------------------------------------------------------------------

/// A whole card that can be pressed. The card is drawn by a container behind
/// the button, which itself shows only that the pointer is on it: a button
/// with a background costs a layer of its own, and dozens of those are slow.
pub fn card_button<'a, M: Msg>(
    content: impl Into<Element<'a, M>>, padding: impl Into<cosmic::iced::Padding>, height: Length, on: bool, press: M,
) -> Element<'a, M> {
    fn style(t: &cosmic::Theme, focused: bool, background: Option<Color>) -> button::Style {
        let c = t.cosmic();
        button::Style {
            background: background.map(Background::Color),
            text_color: Some(c.on_bg_component_color().into()),
            icon_color: Some(c.on_bg_component_color().into()),
            border_radius: CORNER.into(),
            outline_width: if focused { 2.0 } else { 0.0 },
            outline_color: c.accent_color().into(),
            ..button::Style::new()
        }
    }
    let component = |t: &cosmic::Theme| t.cosmic().background(t.transparent).component.clone();
    let pressed = button::custom(content)
        .padding(padding)
        .width(Length::Fill)
        .height(height)
        .class(theme::Button::Custom {
            active: Box::new(move |f, t| style(t, f, None)),
            disabled: Box::new(move |t| style(t, false, None)),
            hovered: Box::new(move |f, t| style(t, f, Some(component(t).hover.into()))),
            pressed: Box::new(move |f, t| style(t, f, Some(component(t).pressed.into()))),
        })
        .on_press(press);
    container(pressed)
        .class(theme::Container::custom(move |t| container::Style {
            background: Some(Background::Color(component(t).base.into())),
            border: Border {
                radius: CORNER.into(),
                width: if on { 2.0 } else { 0.0 },
                color: if on { t.cosmic().accent_color().into() } else { Color::TRANSPARENT },
            },
            ..Default::default()
        }))
        .into()
}

/// A line in a list that can be pressed: nothing behind it until the pointer
/// is there, or a shade when it is the chosen one.
pub fn line_button<'a, M: Msg>(content: impl Into<Element<'a, M>>, on: bool, press: M) -> Element<'a, M> {
    let style = move |t: &cosmic::Theme, focused: bool, alpha: f32| {
        let c = t.cosmic();
        let mut back: Color = c.on_bg_component_color().into();
        back.a = if on { alpha + 0.09 } else { alpha };
        button::Style {
            background: (back.a > 0.0).then_some(Background::Color(back)),
            text_color: Some(c.on_bg_component_color().into()),
            icon_color: Some(c.on_bg_component_color().into()),
            border_radius: 10.0.into(),
            outline_width: if focused { 2.0 } else { 0.0 },
            outline_color: c.accent_color().into(),
            ..button::Style::new()
        }
    };
    button::custom(content)
        .padding([6, 10])
        .width(Length::Fill)
        .class(theme::Button::Custom {
            active: Box::new(move |f, t| style(t, f, 0.0)),
            disabled: Box::new(move |t| style(t, false, 0.0)),
            hovered: Box::new(move |f, t| style(t, f, 0.06)),
            pressed: Box::new(move |f, t| style(t, f, 0.1)),
        })
        .on_press(press)
        .into()
}

/// A choice among a few.
pub fn chip<'a, M: Msg>(label: impl Into<Cow<'a, str>> + 'a, on: bool, press: M) -> Element<'a, M> {
    let style = move |t: &cosmic::Theme, focused: bool, hover: bool| {
        let c = t.cosmic();
        let part = c.background(t.transparent).component.clone();
        let (back, ink) = if on {
            (c.accent_color().into(), c.on_accent_color())
        } else {
            // A shade of the text, so that it shows on the page and on a card.
            let mut shade: Color = part.on.into();
            shade.a = if hover { 0.18 } else { 0.1 };
            (shade, part.on)
        };
        button::Style {
            background: Some(Background::Color(back)),
            text_color: Some(ink.into()),
            icon_color: Some(ink.into()),
            border_radius: 16.0.into(),
            outline_width: if focused { 2.0 } else { 0.0 },
            outline_color: c.accent_color().into(),
            ..button::Style::new()
        }
    };
    button::custom(text::body(label).wrapping(Wrapping::None))
        .padding([5, 14])
        .class(theme::Button::Custom {
            active: Box::new(move |f, t| style(t, f, false)),
            disabled: Box::new(move |t| style(t, false, false)),
            hovered: Box::new(move |f, t| style(t, f, true)),
            pressed: Box::new(move |f, t| style(t, f, true)),
        })
        .on_press(press)
        .into()
}

/// A round button with an icon, for tools: filled when it is the chosen one.
/// `press` None is shown but cannot be pressed.
pub fn tool<'a, M: Msg>(
    icon: icon::Icon, size: f32, label: impl Into<Cow<'a, str>> + 'a, on: bool, press: Option<M>,
) -> Element<'a, M> {
    let style = move |t: &cosmic::Theme, focused: bool, shade: f32, strength: f32| {
        let c = t.cosmic();
        let part = c.background(t.transparent).component.clone();
        let mut ink: Color = if on { c.on_accent_color().into() } else { part.on.into() };
        // Icons are painted without regard to alpha, so it is mixed here.
        let under: Color = c.background(false).base.into();
        let mix = |a: f32, b: f32| a * strength + b * (1.0 - strength);
        ink = Color { r: mix(ink.r, under.r), g: mix(ink.g, under.g), b: mix(ink.b, under.b), a: 1.0 };
        let back = if on {
            Some(c.accent_color().into())
        } else {
            let on: Color = part.on.into();
            (shade > 0.0).then_some(Color { a: shade, ..on })
        };
        button::Style {
            background: back.map(Background::Color),
            text_color: Some(ink),
            icon_color: Some(ink),
            border_radius: (size / 2.0).into(),
            outline_width: if focused { 2.0 } else { 0.0 },
            outline_color: c.accent_color().into(),
            ..button::Style::new()
        }
    };
    let b = button::custom(container(icon).center(Length::Fill))
        .width(size)
        .height(size)
        .padding(0)
        .class(theme::Button::Custom {
            active: Box::new(move |f, t| style(t, f, 0.0, 1.0)),
            disabled: Box::new(move |t| style(t, false, 0.0, 0.35)),
            hovered: Box::new(move |f, t| style(t, f, 0.1, 1.0)),
            pressed: Box::new(move |f, t| style(t, f, 0.18, 1.0)),
        })
        .on_press_maybe(press);
    widget::tooltip(b, text::caption(label), widget::tooltip::Position::Bottom).into()
}

// --- icons ------------------------------------------------------------------------

/// One of the programs' own icons, in the colour of the text.
pub fn symbol(svg: &'static [u8], size: u16) -> icon::Icon {
    let mut handle = icon::from_svg_bytes(svg);
    handle.symbolic = true;
    icon::icon(handle).size(size)
}

/// One from the icon theme.
pub fn named(name: &'static str, size: u16) -> icon::Icon {
    icon::from_name(name).symbolic(true).size(size).icon()
}

pub fn colored<'a, M: Msg>(i: icon::Icon, color: fn(&cosmic::Theme) -> Color) -> Element<'a, M> {
    i.class(theme::Svg::Custom(std::rc::Rc::new(move |t| widget::svg::Style { color: Some(color(t)) }))).into()
}

// --- layout -----------------------------------------------------------------------

/// Equal parts in rows. The last row is filled with nothing.
pub fn grid<'a, M: Msg>(items: Vec<Element<'a, M>>, columns: usize, gap: f32) -> Element<'a, M> {
    let mut rows = column::with_capacity(items.len() / columns + 1).spacing(gap);
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let mut line = row![].spacing(gap);
        for _ in 0..columns {
            let item = items.next().unwrap_or_else(|| space::horizontal().into());
            line = line.push(container(item).width(Length::FillPortion(1)));
        }
        rows = rows.push(line);
    }
    rows.into()
}

/// A page with nothing on it, and why.
pub fn empty<'a, M: Msg>(
    icon: icon::Icon, title: impl Into<Cow<'a, str>> + 'a, below: impl Into<Cow<'a, str>> + 'a,
    button: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let mut c = column::with_capacity(4)
        .push(colored(icon, |t| {
            let mut c: Color = t.cosmic().on_bg_component_color().into();
            c.a = 0.5;
            c
        }))
        .push(text::title4(title))
        .push(
            container(text::body(below).align_x(Alignment::Center).class(theme::Text::Custom(soft_style)))
                .max_width(420.0),
        )
        .spacing(GAP)
        .align_x(Alignment::Center);
    c = c.push_maybe(button);
    container(c).center(Length::Fill).padding(24).into()
}

/// Something went wrong, on a card with a button that takes it away.
pub fn notice<'a, M: Msg>(what: &'a str, close: M) -> Element<'a, M> {
    let bar = row![
        colored(named("dialog-warning-symbolic", 16), |t| t.cosmic().warning_text_color().into()),
        text::body(what).width(Length::Fill),
        button::text(crate::words::tr("Stäng", "Close")).on_press(close),
    ]
    .spacing(GAP)
    .align_y(Alignment::Center);
    container(bar).padding(12).class(theme::Container::Card).into()
}
