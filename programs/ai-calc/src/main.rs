//! ai-calc: a calculator that understands units, currencies and Swedish,
//! in a window, in COSMIC's launcher and on the command line.
//!
//!     ai-calc                       the window
//!     ai-calc convert               the window, on the page with units
//!     ai-calc 5 mil i km            writes the answer
//!     ai-calc --launcher 20 usd     the answer, what to copy and the day of the
//!                                   rates on a line each, for ai-launcher
//!     ai-calc-launcher              pop-launcher's plugin (a link to ai-calc)

mod app;
mod engine;
mod launcher;
mod rates;
mod units;

use std::time::Duration;

use ai_shared::words::{sv, tr};

/// The window's size when it opens.
const SIZE: (f32, f32) = (440.0, 680.0);

fn main() {
    if ai_shared::clip::held() {
        return;
    }
    let mut args = std::env::args();
    let me = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    if me.ends_with("ai-calc-launcher") {
        return launcher::main();
    }
    match args.first().map(String::as_str) {
        None => window(false),
        Some("convert") if args.len() == 1 => window(true),
        Some("-h" | "--help") => println!("usage: ai-calc [convert | CALCULATION]"),
        Some("--launcher") => std::process::exit(line(&args[1..].join(" "), true)),
        _ => std::process::exit(line(&args.join(" "), false)),
    }
}

fn window(convert: bool) {
    let settings = cosmic::app::Settings::default()
        .size(cosmic::iced::Size::new(SIZE.0, SIZE.1))
        .size_limits(cosmic::iced::Limits::NONE.min_width(360.0).min_height(420.0));
    if let Err(e) = cosmic::app::run::<app::Calc>(settings, convert) {
        eprintln!("ai-calc: {e}");
        std::process::exit(1);
    }
}

/// On the command line: the answer, or why there is none.
fn line(what: &str, launcher: bool) -> i32 {
    let ask = |r: &rates::Saved| engine::Engine::new(sv(), r.rates.clone(), Duration::from_secs(5)).answer(what);
    let mut saved = rates::saved();
    let mut answer = ask(&saved);
    let money = matches!(&answer, Err(engine::Problem::NoRates)) || matches!(&answer, Ok(a) if a.money);
    if money && saved.old() {
        match rates::fetch() {
            Ok(new) => {
                saved = new;
                answer = ask(&saved);
            }
            Err(e) => eprintln!("ai-calc: {e}"),
        }
    }
    let why = match answer {
        Ok(a) => {
            println!("{}", a.text);
            if launcher {
                println!("{}\n{}", a.plain, if a.money { saved.day.as_str() } else { "" });
            }
            return 0;
        }
        Err(engine::Problem::Nothing) => tr("Det gick inte att förstå.", "That could not be understood.").to_string(),
        Err(engine::Problem::NoRates) => tr("Inga växelkurser.", "No exchange rates.").to_string(),
        Err(engine::Problem::TooLong) => tr("Det tar för lång tid att räkna ut.", "It takes too long to calculate.").to_string(),
        Err(engine::Problem::Wrong(why)) => why,
    };
    eprintln!("ai-calc: {why}");
    1
}
