//! What has been copied. Normally kept in memory (XDG_RUNTIME_DIR), so that
//! it is gone when one logs out and never ends up in the snapshots of /home.

use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::{self, Cursor},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::Arc,
};

use ai_shared::{clip, files, words::now};
use serde::{Deserialize, Serialize};

/// So many things are kept, apart from those that are pinned.
const KEPT: usize = 300;
/// The pictures together, in bytes.
const PICTURES: u64 = 200 << 20;
/// The longest side of the small copy that is shown in the list.
const SMALL: u32 = 480;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Text(String),
    /// Addresses of files, as in file:///home/…
    Files(Vec<String>),
    /// The bytes are in a file of their own, and a small copy beside it.
    Picture { kind: String, width: u32, height: u32, bytes: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// From the content, so the same thing is never there twice.
    pub id: u64,
    pub time: i64,
    pub pinned: bool,
    pub what: What,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Keep the history when one has logged out.
    pub keep: bool,
    pub paused: bool,
}

pub fn settings_file() -> PathBuf {
    files::config_dir().join("ai-clipboard/settings.json")
}

/// Where the history is with these settings.
pub fn dir(s: &Settings) -> PathBuf {
    let in_memory = files::runtime_dir().filter(|_| !s.keep);
    in_memory.unwrap_or_else(files::state_dir).join("ai-clipboard")
}

/// The newest first, for the window.
pub fn read(dir: &Path) -> Vec<Entry> {
    files::load(&dir.join("history.json"))
}

pub fn small(dir: &Path, id: u64) -> PathBuf {
    dir.join(format!("{id:016x}.small.png"))
}

fn whole(dir: &Path, id: u64) -> PathBuf {
    dir.join(format!("{id:016x}"))
}

pub struct Store {
    dir: PathBuf,
    all: Vec<Entry>,
}

fn id(of: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

impl Store {
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let all = read(&dir);
        Ok(Self { dir, all })
    }

    fn save(&self) -> io::Result<()> {
        files::save(&self.dir.join("history.json"), &self.all)
    }

    pub fn text(&mut self, s: &str) -> io::Result<()> {
        if s.trim().is_empty() {
            return Ok(());
        }
        self.add(id(&s), What::Text(s.into()))
    }

    pub fn files(&mut self, all: Vec<String>) -> io::Result<()> {
        if all.is_empty() {
            return Ok(());
        }
        self.add(id(&all), What::Files(all))
    }

    pub fn picture(&mut self, kind: &str, bytes: &[u8]) -> io::Result<()> {
        let id = id(&bytes);
        if !whole(&self.dir, id).exists() {
            let image = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?.decode().map_err(io::Error::other)?;
            let (width, height) = (image.width(), image.height());
            let less = if width.max(height) > SMALL { image.thumbnail(SMALL, SMALL) } else { image };
            let mut png = Vec::new();
            less.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).map_err(io::Error::other)?;
            files::write(&small(&self.dir, id), &png, 0o600)?;
            files::write(&whole(&self.dir, id), bytes, 0o600)?;
            return self.add(id, What::Picture { kind: kind.into(), width, height, bytes: bytes.len() as u64 });
        }
        match self.all.iter().find(|e| e.id == id).cloned() {
            Some(e) => self.add(id, e.what),
            None => Ok(()),
        }
    }

    /// First in the list, also when it was there before.
    fn add(&mut self, id: u64, what: What) -> io::Result<()> {
        let old = self.all.iter().position(|e| e.id == id).map(|i| self.all.remove(i));
        self.all.insert(0, Entry { id, time: now(), pinned: old.is_some_and(|e| e.pinned), what });
        self.trim();
        self.save()
    }

    /// The oldest are forgotten, but never what is pinned.
    fn trim(&mut self) {
        let (mut n, mut size) = (0, 0);
        let mut gone = Vec::new();
        self.all.retain(|e| {
            let bytes = if let What::Picture { bytes, .. } = e.what { bytes } else { 0 };
            if e.pinned {
                return true;
            }
            n += 1;
            size += bytes;
            // The newest one stays however large it is.
            let stays = n == 1 || (n <= KEPT && (bytes == 0 || size <= PICTURES));
            if !stays {
                gone.push(e.id);
            }
            stays
        });
        gone.into_iter().for_each(|id| self.erase(id));
    }

    fn erase(&self, id: u64) {
        let _ = fs::remove_file(whole(&self.dir, id));
        let _ = fs::remove_file(small(&self.dir, id));
    }

    pub fn remove(&mut self, id: u64) -> io::Result<()> {
        self.all.retain(|e| e.id != id);
        self.erase(id);
        self.save()
    }

    pub fn pin(&mut self, id: u64) -> io::Result<()> {
        if let Some(e) = self.all.iter_mut().find(|e| e.id == id) {
            e.pinned = !e.pinned;
        }
        self.trim();
        self.save()
    }

    /// Forget everything that is not pinned.
    pub fn clear(&mut self) -> io::Result<()> {
        let gone: Vec<u64> = self.all.iter().filter(|e| !e.pinned).map(|e| e.id).collect();
        self.all.retain(|e| e.pinned);
        gone.into_iter().for_each(|id| self.erase(id));
        self.save()
    }

    /// To put on the clipboard again. It becomes the newest.
    pub fn take(&mut self, id: u64) -> io::Result<clip::Data> {
        let e = self.all.iter().find(|e| e.id == id).cloned().ok_or(io::ErrorKind::NotFound)?;
        let data = match &e.what {
            What::Text(s) => clip::text(s),
            What::Files(all) => as_files(all),
            What::Picture { kind, .. } => vec![(kind.clone(), fs::read(whole(&self.dir, id))?.into())],
        };
        self.add(id, e.what)?;
        Ok(data)
    }

    /// Everything to another place: memory or disk.
    pub fn move_to(&mut self, dir: PathBuf) -> io::Result<()> {
        if dir == self.dir {
            return Ok(());
        }
        let new = Self { all: self.all.clone(), ..Self::open(dir)? };
        for e in &self.all {
            if matches!(e.what, What::Picture { .. }) {
                files::write(&whole(&new.dir, e.id), &fs::read(whole(&self.dir, e.id))?, 0o600)?;
                files::write(&small(&new.dir, e.id), &fs::read(small(&self.dir, e.id))?, 0o600)?;
            }
        }
        new.save()?;
        // Nothing stays where it is no longer looked for.
        for e in &self.all {
            self.erase(e.id);
        }
        let _ = fs::remove_file(self.dir.join("history.json"));
        *self = new;
        Ok(())
    }
}

/// As the file managers want it, and as text for everything else.
fn as_files(all: &[String]) -> clip::Data {
    let list: Arc<[u8]> = all.iter().map(|f| format!("{f}\r\n")).collect::<String>().into_bytes().into();
    let copied: Arc<[u8]> = format!("copy\n{}", all.join("\n")).into_bytes().into();
    let paths: Vec<String> = all.iter().map(|f| path(f)).collect();
    let mut data = vec![("text/uri-list".to_string(), list), ("x-special/gnome-copied-files".to_string(), copied)];
    data.extend(clip::text(&paths.join("\n")));
    data
}

/// The path in "file:///home/felix/en%20bild.png".
pub fn path(address: &str) -> String {
    let Some(rest) = address.strip_prefix("file://") else { return address.into() };
    let rest = rest.find('/').map_or(rest, |i| &rest[i..]);
    let mut out = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(v) if b[i] == b'%' => {
                out.push(v);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (Store, PathBuf) {
        let d = std::env::temp_dir().join(format!("ai-clipboard-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        (Store::open(d.join("a")).unwrap(), d)
    }

    fn png(w: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbaImage::new(w, 10).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn the_newest_first_and_never_twice() {
        let (mut s, d) = store("order");
        for t in ["a", "b", "  \n", "a"] {
            s.text(t).unwrap();
        }
        let all = read(&s.dir);
        assert_eq!(all.iter().map(|e| e.what.clone()).collect::<Vec<_>>(), [What::Text("a".into()), What::Text("b".into())]);
        // What is taken comes first.
        let data = s.take(all[1].id).unwrap();
        assert_eq!(&*data[0].1, b"b");
        assert_eq!(s.all[0].what, What::Text("b".into()));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn old_things_go_and_pinned_things_stay() {
        let (mut s, d) = store("trim");
        s.text("fäst").unwrap();
        let id = s.all[0].id;
        s.pin(id).unwrap();
        for i in 0..KEPT + 20 {
            s.all.insert(0, Entry { id: i as u64, time: 0, pinned: false, what: What::Text(i.to_string()) });
        }
        s.text("ny").unwrap();
        assert_eq!(s.all.len(), KEPT + 1);
        assert_eq!(s.all.last().unwrap().id, id);
        s.clear().unwrap();
        assert_eq!(s.all.len(), 1);
        s.remove(id).unwrap();
        assert!(read(&s.dir).is_empty());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn pictures_and_moving() {
        let (mut s, d) = store("pictures");
        s.picture("image/png", &png(1000)).unwrap();
        s.text("x").unwrap();
        s.picture("image/png", &png(1000)).unwrap();
        assert_eq!(s.all.len(), 2);
        let id = s.all[0].id;
        assert!(s.picture("image/png", b"trasig").is_err());
        s.move_to(d.join("b")).unwrap();
        assert_eq!(fs::read_dir(d.join("a")).unwrap().count(), 0);
        assert_eq!(read(&d.join("b")).len(), 2);
        assert!(small(&d.join("b"), id).exists());
        assert_eq!(&*s.take(id).unwrap()[0].1, png(1000));
        s.clear().unwrap();
        assert_eq!(fs::read_dir(d.join("b")).unwrap().count(), 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn addresses() {
        assert_eq!(path("file:///home/felix/en%20bild%C3%A5.png"), "/home/felix/en bildå.png");
        assert_eq!(path("file://dator/a%2"), "/a%2");
        assert_eq!(path("https://a.se/%20"), "https://a.se/%20");
    }
}
