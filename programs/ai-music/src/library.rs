//! The songs in the music folder. What was read about them is kept, so that
//! only new and changed files are opened the next time.

use std::{
    collections::{BTreeMap, HashMap, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering::Relaxed}},
    time::UNIX_EPOCH,
};

use ai_shared::{files, words::{fold, order, tr}};
use lofty::{
    file::{AudioFile, TaggedFileExt},
    picture::PictureType,
    tag::{Accessor, ItemKey},
};
use serde::{Deserialize, Serialize};

const ENDINGS: [&str; 15] =
    ["mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "mp4", "aac", "wav", "aiff", "aif", "caf", "mka", "mp2"];
/// The longest side of the covers that are kept.
const COVER: u32 = 400;
/// Read again when more is kept about the songs than before.
const VERSION: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: u32,
    pub disc: u32,
    pub track: u32,
    pub seconds: f64,
    /// The name of its picture in [`covers`].
    pub cover: Option<u64>,
    changed: u64,
    size: u64,
}

impl Song {
    pub fn artist(&self) -> &str {
        if self.artist.is_empty() { tr("Okänd artist", "Unknown artist") } else { &self.artist }
    }

    fn place(&self) -> (u32, u32, &Path) {
        (self.disc, self.track, &self.path)
    }
}

#[derive(Debug, Clone)]
pub struct Album {
    pub name: String,
    pub artist: String,
    pub year: u32,
    pub cover: Option<u64>,
    pub songs: Vec<Arc<Song>>,
    /// What it is searched by.
    pub folded: String,
}

#[derive(Debug, Clone, Default)]
pub struct Library {
    /// By artist, album and place on it.
    pub songs: Vec<Arc<Song>>,
    pub folded: Vec<String>,
    pub albums: Vec<Album>,
    /// Name, and the places of the albums.
    pub artists: Vec<(String, Vec<usize>)>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    version: u32,
    songs: Vec<Song>,
}

fn kept_file() -> PathBuf {
    files::cache_dir().join("ai-music/library.json")
}

pub fn covers() -> PathBuf {
    files::cache_dir().join("ai-music/covers")
}

pub fn cover_file(id: u64) -> PathBuf {
    covers().join(format!("{id:016x}.jpg"))
}

pub fn is_music(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| ENDINGS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Every music file below, also behind links, but not in hidden folders.
pub fn find(dir: &Path, deep: usize, out: &mut Vec<PathBuf>) {
    // Links that go round in circles.
    if deep > 12 {
        return;
    }
    let Ok(all) = fs::read_dir(dir) else { return };
    let mut all: Vec<PathBuf> = all.flatten().map(|e| e.path()).collect();
    all.sort();
    for p in all {
        if p.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b".")) {
            continue;
        }
        if p.is_dir() {
            find(&p, deep + 1, out);
        } else if is_music(&p) {
            out.push(p);
        }
    }
}

/// What was known the last time, at once.
pub fn known() -> Library {
    let kept: Kept = files::load(&kept_file());
    if kept.version != VERSION { Library::default() } else { Library::new(kept.songs) }
}

/// Look through the folder. None when nothing has changed.
pub fn scan(dir: &Path) -> Option<Library> {
    let kept: Kept = files::load(&kept_file());
    let old: HashMap<PathBuf, Song> = match kept.version {
        VERSION => kept.songs.into_iter().map(|s| (s.path.clone(), s)).collect(),
        _ => HashMap::new(),
    };
    let mut paths = Vec::new();
    find(dir, 0, &mut paths);
    let _ = fs::create_dir_all(covers());
    let changed = AtomicUsize::new(0);
    let songs = read_all(&paths, |p| {
        let same = old.get(p).filter(|s| stamp(p) == Some((s.changed, s.size)));
        if let Some(s) = same {
            return Some(s.clone());
        }
        changed.fetch_add(1, Relaxed);
        read(p)
    });
    if changed.load(Relaxed) == 0 && songs.len() == old.len() {
        return None;
    }
    let kept = Kept { version: VERSION, songs };
    if let Err(e) = files::save(&kept_file(), &kept) {
        eprintln!("ai-music: {e}");
    }
    Some(Library::new(kept.songs))
}

/// With several threads, since most of the time is waiting for the disk.
fn read_all(paths: &[PathBuf], one: impl Fn(&Path) -> Option<Song> + Sync) -> Vec<Song> {
    let (next, all) = (AtomicUsize::new(0), Mutex::new(Vec::with_capacity(paths.len())));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(p) = paths.get(next.fetch_add(1, Relaxed)) {
                    if let Some(song) = one(p) {
                        all.lock().unwrap_or_else(|e| e.into_inner()).push(song);
                    }
                }
            });
        }
    });
    all.into_inner().unwrap_or_else(|e| e.into_inner())
}

fn stamp(p: &Path) -> Option<(u64, u64)> {
    let m = fs::metadata(p).ok()?;
    let changed = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some((changed, m.len()))
}

/// What is written in the file about the song. Without it, the file's name.
pub fn read(p: &Path) -> Option<Song> {
    let (changed, size) = stamp(p)?;
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut song = Song { path: p.into(), title: stem, changed, size, ..Default::default() };
    let Ok(file) = lofty::read_from_path(p) else {
        // Something else may still be able to play it.
        return Some(song);
    };
    song.seconds = file.properties().duration().as_secs_f64();
    let mut picture = None;
    if let Some(tag) = file.primary_tag().or(file.first_tag()) {
        let clean = |s: Option<std::borrow::Cow<'_, str>>| s.map(|s| s.trim().to_string()).unwrap_or_default();
        let title = clean(tag.title());
        if !title.is_empty() {
            song.title = title;
        }
        song.artist = clean(tag.artist());
        song.album = clean(tag.album());
        song.album_artist = clean(tag.get_string(ItemKey::AlbumArtist).map(Into::into));
        song.track = tag.track().unwrap_or_default();
        song.disc = tag.disk().unwrap_or(1).max(1);
        song.year = tag.date().map_or(0, |d| u32::from(d.year));
        let all = tag.pictures();
        picture = all.iter().find(|p| p.pic_type() == PictureType::CoverFront).or(all.first()).map(|p| p.data().to_vec());
    }
    song.cover = picture.and_then(|b| keep_cover(&b)).or_else(|| beside(p.parent()?).and_then(|b| keep_cover(&b)));
    Some(song)
}

/// cover.jpg and the like in the same folder.
fn beside(dir: &Path) -> Option<Vec<u8>> {
    const NAMES: [&str; 5] = ["cover", "folder", "front", "album", "omslag"];
    let mut found: Vec<(usize, PathBuf)> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let ending = p.extension()?.to_str()?.to_ascii_lowercase();
            let stem = p.file_stem()?.to_str()?.to_lowercase();
            let place = NAMES.iter().position(|n| *n == stem)?;
            ["jpg", "jpeg", "png", "webp"].contains(&ending.as_str()).then_some((place, p))
        })
        .collect();
    found.sort();
    fs::read(&found.first()?.1).ok()
}

/// A small copy of the picture, once for all songs that have the same.
fn keep_cover(bytes: &[u8]) -> Option<u64> {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    let id = h.finish();
    let to = cover_file(id);
    if !to.exists() {
        let image = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.decode().ok()?;
        let small = if image.width().max(image.height()) > COVER { image.thumbnail(COVER, COVER) } else { image };
        let mut jpeg = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88);
        small.to_rgb8().write_with_encoder(encoder).ok()?;
        files::write(&to, &jpeg, 0o644).ok()?;
    }
    Some(id)
}

impl Library {
    pub fn new(songs: Vec<Song>) -> Self {
        // Songs with the same album name belong together when the album
        // artist is the same, or else when they lie in the same folder.
        let mut groups: BTreeMap<(String, String), Vec<Arc<Song>>> = BTreeMap::new();
        let mut loose = Vec::new();
        for s in songs.into_iter().map(Arc::new) {
            if s.album.is_empty() {
                loose.push(s);
                continue;
            }
            let who = if s.album_artist.is_empty() {
                s.path.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned()
            } else {
                fold(&s.album_artist)
            };
            groups.entry((fold(&s.album), who)).or_default().push(s);
        }
        let mut albums: Vec<Album> = groups.into_values().map(album).collect();
        albums.sort_by_cached_key(|a| (order(&a.artist), a.year, order(&a.name)));
        let mut artists: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, a) in albums.iter().enumerate() {
            match artists.last_mut() {
                Some((name, all)) if fold(name) == fold(&a.artist) => all.push(i),
                _ => artists.push((a.artist.clone(), vec![i])),
            }
        }
        loose.sort_by_cached_key(|s| (order(&s.artist), order(&s.title)));
        let songs: Vec<Arc<Song>> = albums.iter().flat_map(|a| a.songs.iter().cloned()).chain(loose).collect();
        let folded = songs.iter().map(|s| fold(&format!("{} {} {}", s.title, s.artist, s.album))).collect();
        Self { songs, folded, albums, artists }
    }

    pub fn at(&self, p: &Path) -> Option<Arc<Song>> {
        self.songs.iter().find(|s| s.path == p).cloned()
    }
}

fn album(mut songs: Vec<Arc<Song>>) -> Album {
    songs.sort_by(|a, b| a.place().cmp(&b.place()));
    let first = &songs[0];
    let artist = if !first.album_artist.is_empty() {
        first.album_artist.clone()
    } else if songs.iter().all(|s| fold(&s.artist) == fold(&first.artist)) {
        first.artist().to_string()
    } else {
        tr("Blandade artister", "Various artists").to_string()
    };
    let mut words = format!("{} {artist}", first.album);
    for s in &songs {
        if !words.contains(&s.artist) {
            words = format!("{words} {}", s.artist);
        }
    }
    Album {
        name: first.album.clone(),
        year: songs.iter().map(|s| s.year).find(|y| *y > 0).unwrap_or_default(),
        cover: songs.iter().find_map(|s| s.cover),
        folded: fold(&words),
        artist,
        songs,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn song(title: &str, artist: &str, album: &str, track: u32) -> Song {
        Song {
            path: format!("/m/{album}/{track} {title}.mp3").into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            track,
            disc: 1,
            ..Default::default()
        }
    }

    #[test]
    fn albums_and_artists() {
        let mut other = song("x", "Yngve", "Vår", 1);
        other.path = "/annan/x.mp3".into();
        let l = Library::new(vec![
            song("två", "Abba", "Höst", 2),
            song("ett", "Abba", "Höst", 1),
            song("a", "Abba", "Vår", 1),
            song("b", "Kent", "Vår", 2),
            other,
            song("ensam", "", "", 0),
        ]);
        let names: Vec<_> = l.albums.iter().map(|a| (a.name.as_str(), a.artist.as_str(), a.songs.len())).collect();
        let mixed = tr("Blandade artister", "Various artists");
        assert_eq!(names, [("Höst", "Abba", 2), ("Vår", mixed, 2), ("Vår", "Yngve", 1)]);
        assert_eq!(l.albums[0].songs[0].title, "ett");
        assert_eq!(l.artists.len(), 3);
        assert_eq!(l.songs.len(), 6);
        assert_eq!(l.songs[5].title, "ensam");
        assert!(ai_shared::words::found(&l.folded[0], "host ab"));
    }

    #[test]
    fn reads_what_is_in_the_file() {
        let args = ["-metadata", "title=Räksmörgås", "-metadata", "artist=Å", "-metadata", "album=Ä",
                    "-metadata", "track=3/9", "-metadata", "date=1998"];
        for name in ["t.mp3", "t.flac", "t.ogg", "t.m4a"] {
            let Some(f) = crate::decode::tests::tone(name, 1.0, &args) else { return };
            let s = read(&f).unwrap();
            assert_eq!((s.title.as_str(), s.artist.as_str(), s.album.as_str()), ("Räksmörgås", "Å", "Ä"), "{name}");
            assert_eq!((s.track, s.disc, s.year), (3, 1, 1998), "{name}");
            assert!((s.seconds - 1.0).abs() < 0.1, "{name}: {}", s.seconds);
        }
        let Some(f) = crate::decode::tests::tone("utan namn.wav", 1.0, &[]) else { return };
        assert_eq!(read(&f).unwrap().title, "utan namn");
    }

    #[test]
    fn only_music() {
        assert!(is_music(Path::new("/a/B.FLAC")));
        assert!(!is_music(Path::new("/a/cover.jpg")));
    }
}
