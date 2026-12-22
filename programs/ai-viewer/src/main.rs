//! ai-viewer: shows pictures quickly, and changes them a little.
//!
//!     ai-viewer [FILE or FOLDER]

mod app;
mod folder;

use std::path::PathBuf;

fn main() {
    if ai_shared::clip::held() {
        return;
    }
    let mut path = None;
    for a in std::env::args_os().skip(1) {
        match a.to_str() {
            Some("-h" | "--help") => {
                println!("usage: ai-viewer [FILE or FOLDER]");
                return;
            }
            Some("--") => {}
            _ => {
                path = Some(std::path::absolute(&a).unwrap_or_else(|_| PathBuf::from(&a)));
                break;
            }
        }
    }
    let settings = cosmic::app::Settings::default()
        .size(cosmic::iced::Size::new(1100.0, 760.0))
        .size_limits(cosmic::iced::Limits::NONE.min_width(420.0).min_height(320.0))
        // The program asks first when something is not saved.
        .exit_on_close(false);
    if let Err(e) = cosmic::app::run::<app::Viewer>(settings, path) {
        eprintln!("ai-viewer: {e}");
        std::process::exit(1);
    }
}
