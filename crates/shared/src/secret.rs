//! Finding what should not be kept or shown: passwords, keys and personal
//! numbers. It guesses from how the text looks, so it can be wrong in both
//! directions; the programs say so where it matters.

use crate::words::fold;

/// Keys that say themselves what they are.
const PREFIXES: [&str; 21] = [
    "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "sk-", "sk_live_", "sk_test_", "rk_live_",
    "xoxb-", "xoxp-", "xapp-", "hf_", "npm_", "pypi-", "AKIA", "ASIA", "AIza", "AGE-SECRET-KEY-",
];

/// Would this whole text be a secret if somebody copied it?
pub fn is_secret(text: &str) -> bool {
    let t = text.trim();
    if t.contains("-----BEGIN ") && t.contains("PRIVATE KEY") {
        return true;
    }
    if t.len() > 4096 {
        return false;
    }
    if is_card(t) {
        return true;
    }
    if t.contains(char::is_whitespace) {
        return false;
    }
    is_key(t)
}

/// One word that looks like a password or a key.
fn is_key(t: &str) -> bool {
    let long = t.chars().count();
    if long >= 16 && PREFIXES.iter().any(|p| t.starts_with(p)) {
        return true;
    }
    // A JSON Web Token
    if t.starts_with("eyJ") && t.matches('.').count() == 2 && long > 30 {
        return true;
    }
    if let Some((_, rest)) = t.split_once("://") {
        // https://name:password@host
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return host.rsplit_once('@').is_some_and(|(who, _)| who.split_once(':').is_some_and(|(_, p)| !p.is_empty()));
    }
    if !(8..=256).contains(&long) || is_email(t) || t.starts_with(['/', '~', '.']) || is_plain_id(t) {
        return false;
    }
    let class = |c: char| match c {
        c if c.is_numeric() => 1,
        c if c.is_uppercase() => 2,
        c if c.is_alphabetic() => 3,
        // Also common in names, paths, times and code
        '-' | '_' | '.' | '/' | ':' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '=' | '"' | '\'' => 4,
        _ => 5,
    };
    let kinds: Vec<u8> = t.chars().map(class).collect();
    let has = |k: u8| kinds.contains(&k);
    if has(1) && has(2) && has(3) && has(5) {
        return true;
    }
    // How often the kind of letter changes. Neither a capital first in a word
    // nor signs between words count, so "iPhone15Pro" and "Kladd-2.29.0.apk"
    // change seldom.
    let inside: Vec<u8> = kinds.iter().copied().filter(|k| *k != 4).collect();
    let changes = inside.windows(2).filter(|w| w[0] != w[1] && (w[0], w[1]) != (2, 3)).count();
    let often = changes * 5 >= long * 2;
    let different = [1, 2, 3, 5].iter().filter(|k| has(**k)).count();
    often && has(1) && (different >= 3 || (has(3) && long >= 10))
}

/// Numbers that identify things but open nothing: hashes, UUIDs, times.
fn is_plain_id(t: &str) -> bool {
    t.chars().all(|c| c.is_ascii_hexdigit() || c == '-') || {
        // 2026-12-22T14:53:29Z, 192.168.1.10:8080, v1.2.3-rc1
        let letters = t.chars().filter(|c| c.is_alphabetic()).count();
        letters <= 3 && t.contains(['-', ':', '.'])
    }
}

fn is_email(t: &str) -> bool {
    let t = t.trim_matches(|c: char| !c.is_alphanumeric());
    t.split_once('@').is_some_and(|(name, host)| {
        !name.is_empty()
            && !host.contains('@')
            && host.rsplit_once('.').is_some_and(|(h, top)| {
                !h.is_empty() && top.chars().count() >= 2 && top.chars().all(char::is_alphabetic)
            })
            && t.chars().all(|c| c.is_alphanumeric() || "@.-_+".contains(c))
    })
}

fn digits(t: &str) -> Vec<u32> {
    t.chars().filter_map(|c| c.to_digit(10)).collect()
}

/// A payment card's number, with the check digit right.
fn is_card(t: &str) -> bool {
    if !t.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-') {
        return false;
    }
    let d = digits(t);
    if !(13..=19).contains(&d.len()) || !(2..=6).contains(&d[0]) {
        return false;
    }
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(i, n)| match i % 2 {
            1 if n * 2 > 9 => n * 2 - 9,
            1 => n * 2,
            _ => *n,
        })
        .sum();
    sum.is_multiple_of(10)
}

/// A Swedish personal number: 19900131-1234, 900131-1234, 9001311234.
fn is_personal_number(t: &str) -> bool {
    let d = digits(t);
    let shape = t.chars().filter(|c| !c.is_ascii_digit()).collect::<String>();
    if !matches!(shape.as_str(), "" | "-" | "+") || !matches!(d.len(), 10 | 12) {
        return false;
    }
    if !shape.is_empty() && !t.is_char_boundary(t.len() - 5) || (!shape.is_empty() && t.find(['-', '+']) != Some(t.len() - 5)) {
        return false;
    }
    let d = &d[d.len() - 10..];
    let (month, day) = (d[2] * 10 + d[3], d[4] * 10 + d[5]);
    // Coordination numbers have 60 added to the day.
    (1..=12).contains(&month) && (1..=31).contains(&(day % 60))
}

fn is_phone(t: &str) -> bool {
    let n = digits(t).len();
    t.chars().all(|c| c.is_ascii_digit() || "+-() /".contains(c))
        && ((t.starts_with('+') && (9..=15).contains(&n))
            || (t.starts_with(['0', '(']) && (8..=12).contains(&n) && digits(t)[0] == 0))
}

fn is_iban(t: &str) -> bool {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    if !(15..=34).contains(&t.len()) || !t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return false;
    }
    if !t[..2].chars().all(|c| c.is_ascii_uppercase()) || !t[2..4].chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let rest = t[4..].chars().chain(t[..4].chars()).filter_map(|c| c.to_digit(36));
    rest.fold(0, |a, d| (a * if d > 9 { 100 } else { 10 } + d) % 97) == 1
}

fn is_ip(t: &str) -> bool {
    let t = t.trim_matches(|c: char| !c.is_ascii_hexdigit());
    let t = t.split(['/', ':']).next().unwrap_or_default();
    let parts: Vec<&str> = t.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok()) && !t.starts_with("0.")
}

/// Words that say that a secret follows.
fn is_label(word: &str) -> bool {
    let w = fold(word);
    let w = w.trim_matches(|c: char| !c.is_alphanumeric());
    ["losenord", "password", "passwd", "passphrase", "losenfras", "pin", "pinkod", "secret", "hemlighet", "token",
     "apikey", "nyckel"]
        .contains(&w)
}

/// Which of the words on a line of a picture should be hidden: addresses,
/// phone numbers, personal numbers, card and account numbers, keys and what
/// stands after "Lösenord:".
pub fn sensitive(line: &[&str]) -> Vec<usize> {
    let mut hit = vec![false; line.len()];
    let trim = |w: &str| w.trim_matches(|c: char| ",;\"'<>[]|".contains(c)).trim_end_matches(['.', ':']).to_string();
    for (i, word) in line.iter().enumerate() {
        let w = trim(word);
        if is_email(&w) || is_ip(&w) || is_key(&w) || is_personal_number(&w) {
            hit[i] = true;
        }
        let ends = word.ends_with([':', '=']);
        if is_label(word) && i + 1 < line.len() {
            // "Lösenord: x", "Lösenord = x"; not "lösenord och namn"
            let sign = matches!(line[i + 1], ":" | "=");
            if ends || sign {
                let next = i + 1 + usize::from(sign);
                if next < line.len() {
                    hit[next] = true;
                }
            }
        } else if let Some((label, value)) = word.split_once(['=', ':'])
            && is_label(label)
            && !value.is_empty()
        {
            hit[i] = true;
        }
    }
    // Numbers are often written in groups: the longest run that is one wins.
    let mut i = 0;
    while i < line.len() {
        let run = (i + 1..=line.len().min(i + 9)).rev().find(|end| {
            let joined = line[i..*end].iter().map(|w| trim(w)).collect::<Vec<_>>().join(" ");
            is_card(&joined) || is_phone(&joined) || is_iban(&joined)
        });
        match run {
            Some(end) => {
                hit[i..end].fill(true);
                i = end;
            }
            None => i += 1,
        }
    }
    (0..line.len()).filter(|i| hit[*i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_and_keys() {
        for s in [
            "kX9$mQ2!", "Tr0ub4dor&3", "Sommar2024!", "aB3dE5gH7jK9mN1p", "x7k2m9p4q1w8",
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789", "sk-proj-abcdefghijklmnop",
            "https://felix:hemligt@example.org/x", "4111 1111 1111 1111",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----",
        ] {
            assert!(is_secret(s), "{s}");
        }
    }

    #[test]
    fn ordinary_things() {
        for s in [
            "hej", "Hej på dig!", "räksmörgås", "https://example.org/a?b=C3#d", "felix@example.org",
            "/usr/share/Doc1/x!", "iPhone15Pro", "getElementById()", "2026-12-22T14:53:29Z", "192.168.1.10:8080",
            "7386a641b2c3d4e5f60718293a4b5c6d7e8f9012", "123e4567-e89b-12d3-a456-426614174000",
            "cargo build --release", "v1.12.0-rc1", "Kladd-2.29.0.apk", "1234567890123", "claude/adoring-tesla-xjnzef",
        ] {
            assert!(!is_secret(s), "{s}");
        }
    }

    fn hidden(line: &str) -> Vec<&str> {
        let words: Vec<&str> = line.split_whitespace().collect();
        sensitive(&words).into_iter().map(|i| words[i]).collect()
    }

    #[test]
    fn what_to_hide_in_a_picture() {
        assert_eq!(hidden("Mejla felix@example.org, tack"), ["felix@example.org,"]);
        assert_eq!(hidden("Ring 070-123 45 67 efter 17"), ["070-123", "45", "67"]);
        assert_eq!(hidden("Personnummer: 19900131-1234"), ["19900131-1234"]);
        assert_eq!(hidden("Kort 4111 1111 1111 1111 gäller"), ["4111", "1111", "1111", "1111"]);
        assert_eq!(hidden("Lösenord: hunter två"), ["hunter"]);
        assert_eq!(hidden("Password = hunter"), ["hunter"]);
        assert_eq!(hidden("IBAN SE45 5000 0000 0583 9825 7466"), ["SE45", "5000", "0000", "0583", "9825", "7466"]);
        assert_eq!(hidden("inet 192.168.1.10/24 brd"), ["192.168.1.10/24"]);
        assert_eq!(hidden("Välj ett lösenord och ett namn"), [""; 0]);
        assert_eq!(hidden("Summa 1 250 000 kr den 2026-12-22"), [""; 0]);
    }

    #[test]
    fn odd_letters_do_not_stop_it() {
        for s in ["", " ", "ååååååååå", "🦀🦀🦀🦀🦀🦀🦀🦀🦀", "1234ö-5678", "@", "a@", "+", "()"] {
            is_secret(s);
            sensitive(&[s, s]);
        }
    }
}
