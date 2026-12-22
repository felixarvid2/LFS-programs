//! Only one of these at a time: the next one gives its files to the first
//! and brings its window forward.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    time::Duration,
};

use ai_shared::files;
use futures::channel::mpsc::UnboundedSender;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Told {
    pub files: Vec<PathBuf>,
    /// From the compositor: the right to come forward.
    pub token: Option<String>,
}

fn socket() -> Option<PathBuf> {
    Some(files::runtime_dir()?.join("ai-music.sock"))
}

pub fn or_tell(files: Vec<PathBuf>) -> Result<(), String> {
    if let Some(mut first) = socket().and_then(|s| UnixStream::connect(s).ok()) {
        let told = Told { files, token: std::env::var("XDG_ACTIVATION_TOKEN").ok() };
        let line = serde_json::to_string(&told).map_err(|e| e.to_string())?;
        return writeln!(first, "{line}").map_err(|e| e.to_string());
    }
    crate::app::run(files)
}

/// Listen to those that come after.
pub fn listen(to: UnboundedSender<Told>) {
    let Some(path) = socket() else { return };
    // Nobody answered there, so it was left by one that was killed.
    let _ = fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else { return };
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            if BufReader::new(s).read_line(&mut line).is_ok()
                && let Ok(told) = serde_json::from_str(&line)
            {
                let _ = to.unbounded_send(told);
            }
        }
    });
}
