//! The other pictures in the same folder, in the order the file manager
//! shows them.

use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
};

use ai_picture::read::is_picture;
use ai_shared::words::fold;

/// "bild 2" comes before "bild 10".
pub fn order(a: &str, b: &str) -> Ordering {
    let (a, b) = (fold(a), fold(b));
    let (mut x, mut y) = (a.as_str(), b.as_str());
    loop {
        let (Some(c), Some(d)) = (x.chars().next(), y.chars().next()) else { return x.len().cmp(&y.len()) };
        if c.is_ascii_digit() && d.is_ascii_digit() {
            let number = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let (n, m) = (number(x), number(y));
            let (p, q) = (x[..n].trim_start_matches('0'), y[..m].trim_start_matches('0'));
            // The longer number is the larger one.
            let o = p.len().cmp(&q.len()).then_with(|| p.cmp(q));
            if o != Ordering::Equal {
                return o;
            }
            (x, y) = (&x[n..], &y[m..]);
        } else {
            if c != d {
                return c.cmp(&d);
            }
            (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]);
        }
    }
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The pictures in a folder.
pub fn inside(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_picture(p) && !name(p).starts_with('.') && p.is_file())
        .collect();
    sort(&mut all);
    all
}

/// All pictures beside this one, and itself even if its name says nothing.
pub fn beside(file: &Path) -> Vec<PathBuf> {
    let mut all = inside(file.parent().unwrap_or(Path::new("/")));
    if !all.iter().any(|p| p == file) {
        all.push(file.to_path_buf());
        sort(&mut all);
    }
    all
}

fn sort(all: &mut [PathBuf]) {
    all.sort_by(|a, b| order(&name(a), &name(b)).then_with(|| a.cmp(b)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_people_count() {
        let mut v = ["bild 10.png", "Bild 2.png", "bild 1.png", "äpple", "bild", "a007", "a7b", "bild 02.png"];
        v.sort_by(|a, b| order(a, b));
        assert_eq!(v, ["a007", "a7b", "äpple", "bild", "bild 1.png", "Bild 2.png", "bild 02.png", "bild 10.png"]);
    }

    #[test]
    fn what_is_beside() {
        let d = std::env::temp_dir().join(format!("ai-viewer-{}", std::process::id()));
        std::fs::create_dir_all(d.join("mapp.png")).unwrap();
        for n in ["b2.jpg", "b10.png", "text.txt", ".gömd.png", "utan ending"] {
            std::fs::write(d.join(n), "").unwrap();
        }
        let names = |f: &str| beside(&d.join(f)).iter().map(|p| name(p)).collect::<Vec<_>>();
        assert_eq!(names("b2.jpg"), ["b2.jpg", "b10.png"]);
        assert_eq!(names("utan ending"), ["b2.jpg", "b10.png", "utan ending"]);
        assert_eq!(names("borta.png"), ["b2.jpg", "b10.png", "borta.png"]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
