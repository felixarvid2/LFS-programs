//! ai-music: plays the songs in the music folder.
//!
//!     ai-music [FILE or FOLDER...]
//!     ai-music key play-pause | next | previous | stop

mod app;
mod decode;
mod keys;
mod library;
mod one;
mod queue;
mod sound;

use std::{path::PathBuf, process::exit};

fn main() {
    let mut args = std::env::args_os().skip(1).peekable();
    let done = match args.peek().and_then(|a| a.to_str()) {
        Some("key") => {
            let key = args.nth(1).unwrap_or_default();
            keys::press(&key.to_string_lossy())
        }
        Some("-h" | "--help") => {
            println!("usage: ai-music [FILE or FOLDER...]\n       ai-music key play-pause | next | previous | stop");
            Ok(())
        }
        _ => {
            // Files are looked for from here, also when another process plays them.
            let files: Vec<PathBuf> = args.filter_map(|a| std::path::absolute(a).ok()).collect();
            one::or_tell(files)
        }
    };
    if let Err(e) = done {
        eprintln!("ai-music: {e}");
        exit(1);
    }
}
