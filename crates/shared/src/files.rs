//! Where files are, settings, and writing without ever losing the old file.

use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};

pub fn home() -> PathBuf {
    env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

fn xdg(name: &str, below_home: &str) -> PathBuf {
    env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(below_home))
}

pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}

pub fn cache_dir() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache")
}

pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share")
}

pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
}

/// Only the user's, in memory, and gone when the user has logged out.
pub fn runtime_dir() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute())
}

/// The user's own directory for "PICTURES", "MUSIC" and so on
/// (~/.config/user-dirs.dirs), or the name below the home directory.
pub fn user_dir(kind: &str, otherwise: &str) -> PathBuf {
    let text = fs::read_to_string(config_dir().join("user-dirs.dirs")).unwrap_or_default();
    parse_user_dir(&text, kind, &home()).unwrap_or_else(|| home().join(otherwise))
}

fn parse_user_dir(text: &str, kind: &str, home: &Path) -> Option<PathBuf> {
    let key = format!("XDG_{kind}_DIR=");
    let value = text.lines().filter_map(|l| l.trim().strip_prefix(&key)).next_back()?.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // Set to the home directory itself means that there is none.
    (path.is_absolute() && path != home).then_some(path)
}

/// The settings of a program, or the usual ones if there are none that can be read.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write(path, &serde_json::to_vec_pretty(value)?, 0o600)
}

/// Write the whole file or nothing: a new file beside it takes its place.
/// A file that exists keeps its permissions; a link stays a link.
pub fn write(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let old = fs::metadata(path).ok();
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    name.push(format!(".{}~", std::process::id()));
    let new = dir.join(name);
    let done = (|| {
        let _ = fs::remove_file(&new);
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&new)?;
        f.write_all(bytes)?;
        if let Some(old) = old {
            f.set_permissions(fs::Permissions::from_mode(old.permissions().mode() & 0o7777))?;
        }
        f.sync_all()?;
        fs::rename(&new, path)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&new);
    }
    done
}

/// A name that no file has: "Bild.png", "Bild 2.png", …
pub fn free_name(dir: &Path, stem: &str, ending: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ending}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{stem} {n}.{ending}"))).find(|p| !p.exists()).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = env::temp_dir().join(format!("ai-shared-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn user_directories() {
        let text = "# comment\nXDG_MUSIC_DIR=\"$HOME/Musik\"\nXDG_PICTURES_DIR=\"/data/Bilder\"\nXDG_VIDEOS_DIR=\"$HOME/\"\n";
        let home = Path::new("/home/f");
        assert_eq!(parse_user_dir(text, "MUSIC", home), Some("/home/f/Musik".into()));
        assert_eq!(parse_user_dir(text, "PICTURES", home), Some("/data/Bilder".into()));
        assert_eq!(parse_user_dir(text, "VIDEOS", home), None);
        assert_eq!(parse_user_dir(text, "DOCUMENTS", home), None);
    }

    #[test]
    fn writing_keeps_permissions_and_links() {
        let d = dir("write");
        let (file, link) = (d.join("a"), d.join("b"));
        write(&file, b"one", 0o600).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        write(&link, b"two", 0o600).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn names_that_are_free() {
        let d = dir("names");
        assert_eq!(free_name(&d, "x", "png"), d.join("x.png"));
        fs::write(d.join("x.png"), "").unwrap();
        fs::write(d.join("x 2.png"), "").unwrap();
        assert_eq!(free_name(&d, "x", "png"), d.join("x 3.png"));
        fs::remove_dir_all(d).unwrap();
    }
}
