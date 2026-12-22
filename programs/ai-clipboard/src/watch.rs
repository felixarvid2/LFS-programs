//! The part that is always running: it sees what is copied, and does what
//! the window asks for.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use ai_shared::{
    clip::{self, Clip, Event, HINT, Offer, TEXT, read_all},
    files,
    secret::is_secret,
};
use serde::{Deserialize, Serialize};

use crate::store::{Settings, Store, dir, settings_file};

/// Longer texts are not kept, nor larger pictures.
const LONGEST: usize = 1 << 20;
const LARGEST: usize = 48 << 20;
/// A program that is asked for what it has copied gets so long.
const WAIT: Duration = Duration::from_secs(3);
const PICTURES: [&str; 5] = ["image/png", "image/jpeg", "image/webp", "image/bmp", "image/gif"];

/// What the window can ask for.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Ask {
    Hello,
    Use(u64),
    Remove(u64),
    Pin(u64),
    Clear,
    Keep(bool),
    Pause(bool),
}

pub fn socket() -> Result<PathBuf, String> {
    let dir = files::runtime_dir().ok_or("XDG_RUNTIME_DIR is not set")?;
    Ok(dir.join("ai-clipboard.sock"))
}

/// From the window: ask, and wait until it is done.
pub fn ask(what: &Ask) -> Result<(), String> {
    let mut s = UnixStream::connect(socket()?).map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let line = serde_json::to_string(what).map_err(|e| e.to_string())?;
    writeln!(s, "{line}").map_err(|e| e.to_string())?;
    let mut answer = String::new();
    BufReader::new(s).read_line(&mut answer).map_err(|e| e.to_string())?;
    match answer.trim() {
        "ok" => Ok(()),
        "" => Err("no answer".into()),
        why => Err(why.into()),
    }
}

struct Watch {
    store: Store,
    settings: Settings,
}

pub fn run() -> Result<(), String> {
    let path = socket()?;
    if ask(&Ask::Hello).is_ok() {
        return Err("it is running already".into());
    }
    let clip = Clip::connect()?;
    // Left by one that was killed.
    let _ = fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let settings: Settings = files::load(&settings_file());
    let store = Store::open(dir(&settings)).map_err(|e| e.to_string())?;
    let watch = Arc::new(Mutex::new(Watch { store, settings }));

    let (sender, asked) = (clip.sender(), watch.clone());
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            answer(&s, &asked, &sender);
        }
    });
    let done = clip.run(|e| {
        if let Event::Copied(offer) = e {
            let mut w = watch.lock().unwrap_or_else(|e| e.into_inner());
            if !w.settings.paused
                && let Err(e) = w.copied(&offer)
            {
                // What was copied is never written here, only what went wrong.
                eprintln!("ai-clipboard: {e}");
            }
        }
        true
    });
    let _ = fs::remove_file(&path);
    done
}

fn answer(mut s: &UnixStream, watch: &Mutex<Watch>, sender: &clip::Sender) {
    let mut line = String::new();
    if BufReader::new(s).read_line(&mut line).is_err() {
        return;
    }
    let done = serde_json::from_str::<Ask>(&line).map_err(|e| e.to_string()).and_then(|ask| {
        let mut w = watch.lock().unwrap_or_else(|e| e.into_inner());
        w.act(ask, sender).map_err(|e| e.to_string())
    });
    let _ = match done {
        Ok(()) => writeln!(s, "ok"),
        Err(e) => writeln!(s, "{e}"),
    };
}

impl Watch {
    fn act(&mut self, ask: Ask, sender: &clip::Sender) -> std::io::Result<()> {
        match ask {
            Ask::Hello => Ok(()),
            Ask::Use(id) => {
                sender.set(self.store.take(id)?);
                Ok(())
            }
            Ask::Remove(id) => self.store.remove(id),
            Ask::Pin(id) => self.store.pin(id),
            Ask::Clear => self.store.clear(),
            Ask::Keep(keep) => {
                let new = Settings { keep, ..self.settings.clone() };
                self.store.move_to(dir(&new))?;
                self.settings = new;
                files::save(&settings_file(), &self.settings)
            }
            Ask::Pause(paused) => {
                self.settings.paused = paused;
                files::save(&settings_file(), &self.settings)
            }
        }
    }

    fn copied(&mut self, offer: &Offer) -> std::io::Result<()> {
        // The password managers say it themselves, whatever the hint contains.
        if offer.has(HINT) {
            return Ok(());
        }
        let get = |kind: &str, most: usize| read_all(offer.receive(kind)?, most, WAIT);
        if offer.has("text/uri-list") {
            let list = String::from_utf8_lossy(&get("text/uri-list", LONGEST)?).into_owned();
            let files = addresses(&list);
            // A browser gives a picture's address too; then the picture is better.
            if files.iter().any(|f| f.starts_with("file://")) {
                return self.store.files(files);
            }
        }
        if let Some(kind) = TEXT.iter().find(|k| offer.has(k)) {
            let text = String::from_utf8_lossy(&get(kind, LONGEST)?).into_owned();
            if !text.trim().is_empty() {
                return if is_secret(&text) { Ok(()) } else { self.store.text(&text) };
            }
        }
        if let Some(kind) = PICTURES.iter().find(|k| offer.has(k)) {
            let bytes = get(kind, LARGEST)?;
            return self.store.picture(kind, &bytes);
        }
        Ok(())
    }
}

fn addresses(list: &str) -> Vec<String> {
    list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(Into::into).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_files() {
        assert_eq!(addresses("# hej\r\nfile:///a%20b\r\n\r\nfile:///c"), ["file:///a%20b", "file:///c"]);
    }
}
