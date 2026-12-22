//! ai-screenshot: takes a picture of a part of the screen, a window or the
//! whole screen, and opens it to be cut, drawn on, read or partly hidden.
//!
//!     ai-screenshot [area | screen | window] [--edit | --copy | --save]
//!
//! Without a choice of what to do, the last one from the toolbar is used.

mod capture;
mod choose;
mod edit;
mod keep;

use std::{
    fs::File,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, exit},
    time::{Duration, Instant},
};

use ai_shared::{
    clip, files,
    words::{number, tr},
};
use choose::{Mode, Then};
use image::RgbaImage;

const USAGE: &str = "usage: ai-screenshot [area | screen | window] [--edit | --copy | --save]";

fn fail(why: &str) -> ! {
    eprintln!("ai-screenshot: {why}");
    keep::tell(tr("Skärmbilden gick inte att ta", "The screenshot could not be taken"), why, None);
    exit(1)
}

fn main() {
    if clip::held() {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [open, file] = args.as_slice()
        && open == "--open"
    {
        return edit::run(Path::new(file));
    }
    let (mut mode, mut then, mut speed) = (Mode::Area, None, false);
    for a in &args {
        match a.as_str() {
            "area" => mode = Mode::Area,
            "screen" => mode = Mode::Screen,
            "window" => mode = Mode::Window,
            "--edit" => then = Some(Then::Edit),
            "--copy" => then = Some(Then::Copy),
            "--save" => then = Some(Then::Save),
            // How long the pictures take, for finding out what is slow.
            "--time" => speed = true,
            "-h" | "--help" => return println!("{USAGE}"),
            _ => {
                eprintln!("{USAGE}");
                exit(2);
            }
        }
    }

    // The key was pressed twice: one is enough.
    let _one = match only_one() {
        Some(f) => f,
        None => return,
    };
    let begun = Instant::now();
    let screens = match capture::Camera::open().and_then(|mut c| c.screens()) {
        Ok(s) => s,
        Err(e) => fail(&e),
    };
    if speed {
        let ms = |t: Duration| number(t.as_secs_f64() * 1000.0, 1);
        for s in &screens {
            println!("{} {} × {}", s.name, s.image.width(), s.image.height());
        }
        return println!("{} ms", ms(begun.elapsed()));
    }
    // Nothing to choose between.
    let (image, then) = if mode == Mode::Screen && screens.len() == 1 {
        let then = then.unwrap_or_else(|| choose::Settings::load().then);
        (screens.into_iter().next().map(|s| s.image), then)
    } else {
        choose::run(screens, mode, then)
    };
    let Some(image) = image else { return };
    drop(_one);
    finish(&image, then);
}

/// Held for as long as the program is choosing.
fn only_one() -> Option<File> {
    let dir = files::runtime_dir().unwrap_or_else(std::env::temp_dir);
    let file = File::options().create(true).append(true).open(dir.join("ai-screenshot.lock")).ok()?;
    file.try_lock().is_ok().then_some(file)
}

fn finish(image: &RgbaImage, then: Then) {
    match then {
        Then::Edit => {
            // The window is a program of its own, that starts from the beginning.
            let file = keep::hand_over(image).unwrap_or_else(|e| fail(&e));
            let me = std::env::current_exe().unwrap_or_else(|_| "ai-screenshot".into());
            let e = Command::new(me).arg("--open").arg(&file).exec();
            fail(&e.to_string());
        }
        Then::Copy => match ai_picture::save::png(image).and_then(|png| clip::copy(&clip::png(png))) {
            Ok(()) => keep::tell(
                tr("Skärmbilden är kopierad", "The screenshot has been copied"),
                tr("Klistra in den där du vill ha den.", "Paste it where you want it."),
                None,
            ),
            Err(e) => fail(&e),
        },
        Then::Save => match keep::save(image) {
            Ok(p) => keep::tell(
                tr("Skärmbilden är sparad", "The screenshot has been saved"),
                &p.file_name().unwrap_or_default().to_string_lossy(),
                Some(&p),
            ),
            Err(e) => fail(&e),
        },
    }
}
