//! The trash that the file manager also shows (freedesktop.org's trash
//! specification): nothing is deleted, it is only moved.

use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

use crate::{
    files::data_dir,
    words::{local, now},
};

/// Where it went, to be able to regret it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thrown {
    pub from: PathBuf,
    file: PathBuf,
    info: PathBuf,
}

fn user() -> u32 {
    // SAFETY: getuid has no arguments and always succeeds.
    unsafe { libc::getuid() }
}

/// The directory where the file's disk is mounted.
fn top(path: &Path) -> io::Result<PathBuf> {
    let disk = fs::metadata(path)?.dev();
    let mut top = path.to_path_buf();
    while let Some(above) = top.parent() {
        if fs::metadata(above)?.dev() != disk {
            break;
        }
        top = above.to_path_buf();
    }
    Ok(top)
}

/// As in a web address, but with the slashes.
fn escaped(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::new();
    for b in path.as_os_str().as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => s.push(*b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

pub fn throw(path: &Path) -> io::Result<Thrown> {
    throw_to(path, &data_dir().join("Trash"))
}

fn throw_to(path: &Path, home: &Path) -> io::Result<Thrown> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let folder = fs::canonicalize(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))?;
    let from = folder.join(name);
    let mode = |d: &Path| fs::DirBuilder::new().recursive(true).mode(0o700).create(d);
    mode(home)?;
    // Moving to another disk would be copying, so each disk has a trash of its own.
    let (trash, written) = if fs::metadata(home)?.dev() == fs::metadata(&folder)?.dev() {
        (home.to_path_buf(), from.clone())
    } else {
        let top = top(&folder)?;
        let below = from.strip_prefix(&top).unwrap_or(&from).to_path_buf();
        (top.join(format!(".Trash-{}", user())), below)
    };
    mode(&trash.join("files"))?;
    mode(&trash.join("info"))?;
    let (y, mo, d, h, mi, s) = local(now());
    let text = format!(
        "[Trash Info]\nPath={}\nDeletionDate={y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}\n",
        escaped(&written)
    );
    let stem = Path::new(name).file_stem().unwrap_or(name).to_string_lossy().into_owned();
    let ending = Path::new(name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 1..10_000 {
        let new = if n == 1 { name.to_string_lossy().into_owned() } else { format!("{stem} {n}{ending}") };
        let info = trash.join("info").join(format!("{new}.trashinfo"));
        // The one who makes this file owns the name, so two can throw at once.
        match fs::OpenOptions::new().write(true).create_new(true).open(&info) {
            Ok(mut f) => f.write_all(text.as_bytes())?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        let file = trash.join("files").join(&new);
        if file.symlink_metadata().is_ok() {
            let _ = fs::remove_file(&info);
            continue;
        }
        if let Err(e) = fs::rename(&from, &file) {
            let _ = fs::remove_file(&info);
            return Err(e);
        }
        return Ok(Thrown { from, file, info });
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Put it back where it was, if nothing else is there now.
pub fn back(t: &Thrown) -> io::Result<()> {
    if t.from.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(&t.file, &t.from)?;
    let _ = fs::remove_file(&t.info);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let d = std::env::temp_dir().join(format!("ai-trash-{}", std::process::id()));
        let (home, file) = (d.join("Trash"), d.join("en bild å.png"));
        fs::create_dir_all(&d).unwrap();
        fs::write(&file, "a").unwrap();
        let first = throw_to(&file, &home).unwrap();
        assert!(!file.exists());
        fs::write(&file, "b").unwrap();
        let second = throw_to(&file, &home).unwrap();
        assert_eq!(second.file, home.join("files/en bild å 2.png"));
        let info = fs::read_to_string(&second.info).unwrap();
        assert!(info.contains("en%20bild%20%C3%A5.png\nDeletionDate=20"), "{info}");
        back(&first).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"a");
        assert!(!first.info.exists());
        // Something new is there: it is not written over.
        assert!(back(&second).is_err());
        assert!(throw_to(&d.join("finns inte"), &home).is_err());
        fs::remove_dir_all(d).unwrap();
    }
}
