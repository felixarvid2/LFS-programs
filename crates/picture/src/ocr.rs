//! Reading the text in a picture. The work is done by Tesseract, a program
//! of its own, and nothing leaves the computer.

use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
};

use ai_shared::{outside, secret, words::tr};
use image::{GrayImage, RgbaImage, imageops};

use crate::ops::{At, Part};

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    /// Where it stands, in the picture's pixels.
    pub part: Part,
    /// Words with the same number stand on the same line, and lines with the
    /// same block belong together.
    pub line: u32,
    pub block: u32,
}

pub fn installed() -> bool {
    outside::exists("tesseract")
}

/// What Tesseract reads best: black on white, with letters large enough.
/// Also how many times larger than the picture it became.
fn prepared(image: &RgbaImage) -> (GrayImage, u32) {
    let mut gray = GrayImage::from_fn(image.width(), image.height(), |x, y| {
        let p = image.get_pixel(x, y).0;
        let light = (u32::from(p[0]) * 54 + u32::from(p[1]) * 183 + u32::from(p[2]) * 19) / 256;
        // Nothing is white.
        let a = u32::from(p[3]);
        image::Luma([((light * a + 255 * (255 - a)) / 255) as u8])
    });
    let mean = gray.as_raw().iter().map(|v| u64::from(*v)).sum::<u64>() / (gray.as_raw().len().max(1) as u64);
    if mean < 128 {
        imageops::invert(&mut gray);
    }
    // Text on a screen is often ten pixels high, and Tesseract wants thirty.
    let (w, h) = gray.dimensions();
    let k = match w.max(h) {
        0..=1300 => 3,
        1301..=3000 => 2,
        _ => 1,
    };
    if k > 1 {
        gray = imageops::resize(&gray, w * k, h * k, imageops::FilterType::CatmullRom);
    }
    (gray, k)
}

/// The Swedish model alone when it is there: it reads English just as well.
/// Together with the English one it loses the dots of å, ä and ö.
fn languages(all: &str) -> String {
    let there = |l: &str| all.lines().any(|x| x.trim() == l);
    if there("swe") { "swe" } else { "eng" }.into()
}

/// All words, in the order they are read. Takes a second or more.
pub fn read(image: &RgbaImage) -> Result<Vec<Word>, String> {
    if !installed() {
        return Err(tr(
            "Programmet tesseract saknas. Det behövs för att läsa text ur bilder.",
            "The program tesseract is missing. It is needed to read text in pictures.",
        )
        .into());
    }
    let there = Command::new("tesseract").arg("--list-langs").output().map_err(|e| e.to_string())?;
    let languages = languages(&String::from_utf8_lossy(&there.stdout));
    let (gray, k) = prepared(image);
    let mut child = Command::new("tesseract")
        .args(["stdin", "stdout", "-l", &languages, "--psm", "3", "--dpi", "200", "-c", "tessedit_create_tsv=1"])
        // Its threads wait for each other more than they work: with four of
        // them a page took 6 seconds, with one 0.4.
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut to = child.stdin.take().ok_or("stdin")?;
    let write = std::thread::spawn(move || {
        let (w, h) = gray.dimensions();
        to.write_all(format!("P5\n{w} {h}\n255\n").as_bytes()).and_then(|()| to.write_all(gray.as_raw()))
    });
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = write.join();
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("tesseract: {}", why.lines().last().unwrap_or_default()));
    }
    Ok(words(&String::from_utf8_lossy(&out.stdout), k))
}

/// The words in Tesseract's table.
fn words(table: &str, k: u32) -> Vec<Word> {
    let mut all: Vec<Word> = Vec::new();
    let mut lines: BTreeMap<(u32, u32, u32), u32> = BTreeMap::new();
    for row in table.lines() {
        let f: Vec<&str> = row.split('\t').collect();
        let [level, _, block, paragraph, line, _, x, y, w, h, sure, text] = f.as_slice() else { continue };
        let n = |s: &str| s.parse::<u32>().unwrap_or_default();
        let text = text.trim();
        // Icons and borders often become a letter that it is not at all sure of.
        if *level != "5" || text.is_empty() || sure.parse::<f32>().unwrap_or_default() < 25.0 {
            continue;
        }
        let next = lines.len() as u32;
        let line = *lines.entry((n(block), n(paragraph), n(line))).or_insert(next);
        let part = Part { x: n(x) / k, y: n(y) / k, w: n(w).div_ceil(k), h: n(h).div_ceil(k) };
        all.push(Word { text: text.into(), part, line, block: n(block) * 1000 + n(paragraph) });
    }
    all
}

/// The words as text, with the lines as in the picture.
pub fn text(words: &[Word]) -> String {
    let mut s = String::new();
    for (i, w) in words.iter().enumerate() {
        if let Some(before) = i.checked_sub(1).map(|i| &words[i]) {
            s.push_str(if before.block != w.block {
                "\n\n"
            } else if before.line != w.line {
                "\n"
            } else {
                " "
            });
        }
        s.push_str(&w.text);
    }
    s
}

/// The word that is meant when somebody points here.
pub fn nearest(words: &[Word], at: At) -> Option<usize> {
    let away = |v: f32, from: u32, long: u32| (from as f32 - v).max(v - (from + long) as f32).max(0.0);
    (0..words.len()).min_by(|a, b| {
        let far = |i: usize| {
            let p = words[i].part;
            // The line matters more than the place on it.
            away(at.x, p.x, p.w) + 20.0 * away(at.y, p.y, p.h)
        };
        far(*a).total_cmp(&far(*b))
    })
}

/// What should perhaps be hidden: addresses, phone numbers, passwords and so
/// on. Words beside each other become one part.
pub fn sensitive(words: &[Word]) -> Vec<Part> {
    let mut all: Vec<Part> = Vec::new();
    let mut from = 0;
    while from < words.len() {
        let to = words[from..].iter().position(|w| w.line != words[from].line).map_or(words.len(), |n| from + n);
        let line = &words[from..to];
        let texts: Vec<String> = line.iter().map(|w| with_at(&w.text)).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let mut last = None;
        for i in secret::sensitive(&texts) {
            // To the sides as far as there is room, but not over the words beside.
            let before = i.checked_sub(1).map_or(0, |i| line[i].part.x + line[i].part.w);
            let after = line.get(i + 1).map_or(u32::MAX, |w| w.part.x);
            let p = grown(line[i].part, before, after);
            match (last, all.last_mut()) {
                (Some(l), Some(part)) if l + 1 == i => *part = both(*part, p),
                _ => all.push(p),
            }
            last = Some(i);
        }
        from = to;
    }
    all
}

/// The sign @ is often read as something else: "annaQexample.org". Where it
/// could be one it is taken for one, since hiding too much is the lesser harm.
fn with_at(word: &str) -> String {
    if word.contains('@') || !word.contains('.') {
        return word.into();
    }
    let letters: Vec<char> = word.chars().collect();
    let small = |i: usize| letters.get(i).is_some_and(|c| c.is_lowercase() || c.is_ascii_digit());
    let at = (1..letters.len()).find(|i| "QGO©®€&".contains(letters[*i]) && small(i - 1) && small(i + 1));
    at.map_or_else(|| word.into(), |at| letters.iter().enumerate().map(|(i, c)| if i == at { '@' } else { *c }).collect())
}

/// Outside the letters: what sticks out says a lot, and the places are not
/// exact. The first letter of a line of digits is often half outside.
fn grown(p: Part, before: u32, after: u32) -> Part {
    let (side, more) = ((p.h * 2 / 3).max(3), (p.h / 5).max(2));
    let y = p.y.saturating_sub(more);
    let x = p.x.saturating_sub(side).max((before + 1).min(p.x));
    let end = (p.x + p.w + side).min(after.saturating_sub(1).max(p.x + p.w));
    Part { x, y, w: end - x, h: p.y + p.h + more - y }
}

fn both(a: Part, b: Part) -> Part {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Part { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
        4\t1\t1\t1\t1\t0\t10\t10\t200\t20\t-1\t\n\
        5\t1\t1\t1\t1\t1\t10\t10\t40\t20\t96.1\tRing\n\
        5\t1\t1\t1\t1\t2\t60\t10\t80\t20\t95\t070-123\n\
        5\t1\t1\t1\t1\t3\t150\t10\t30\t20\t95\t45\n\
        5\t1\t1\t1\t1\t4\t190\t10\t30\t20\t95\t67\n\
        5\t1\t1\t1\t2\t1\t10\t40\t30\t20\t95\teller\n\
        5\t1\t1\t1\t2\t2\t60\t40\t90\t20\t95\tfelix@example.org\n\
        5\t1\t2\t1\t1\t1\t10\t90\t90\t20\t95\tTack!\n\
        5\t1\t2\t1\t1\t2\t300\t90\t9\t20\t4\t|\n";

    #[test]
    fn a_table_becomes_words() {
        let w = words(TABLE, 2);
        assert_eq!(w.len(), 7);
        assert_eq!(text(&w), "Ring 070-123 45 67\neller felix@example.org\n\nTack!");
        assert_eq!(w[1].part, Part { x: 30, y: 5, w: 40, h: 10 });
        assert_eq!(nearest(&w, At::new(35.0, 9.0)), Some(1));
        assert_eq!(nearest(&w, At::new(500.0, 22.0)), Some(5));
        assert_eq!(nearest(&[], At::new(1.0, 1.0)), None);
        let s = sensitive(&w);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], Part { x: 26, y: 3, w: 90, h: 14 });
        assert!(words("nonsense\n5\t1", 1).is_empty());
    }

    #[test]
    fn a_sign_that_is_read_wrong() {
        assert_eq!(with_at("annaQexample.org"), "anna@example.org");
        assert_eq!(with_at("bo.ek©example.org,"), "bo.ek@example.org,");
        for s in ["www.example.org", "v1.20.3", "Qt.io", "192.168.10.1", "hej"] {
            assert_eq!(with_at(s), s);
        }
    }

    #[test]
    fn which_languages() {
        assert_eq!(languages("List of available languages (3):\neng\nosd\nswe\n"), "swe");
        assert_eq!(languages("eng\n"), "eng");
        assert_eq!(languages(""), "eng");
    }

    /// With the real program, where it is installed.
    #[test]
    fn real_text() {
        if !installed() {
            return;
        }
        for (paper, ink) in [([255; 3], [20; 3]), ([27; 3], [230; 3])] {
            let mut im = RgbaImage::from_pixel(700, 160, image::Rgba([paper[0], paper[1], paper[2], 255]));
            crate::letters::write(&mut im, At::new(20.0, 20.0), "Räksmörgåsen kostar 85 kr", ink, 2.0);
            crate::letters::write(&mut im, At::new(20.0, 80.0), "Skriv till anna@example.org", ink, 2.0);
            let got = read(&im).unwrap();
            assert!(text(&got).contains("Räksmörgåsen kostar 85 kr"), "{}", text(&got));
            assert_eq!(sensitive(&got).len(), 1, "{got:?}");
        }
    }
}
