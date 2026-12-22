//! Swedish or English, and how numbers, sizes and times are written.

/// Swedish when the session's language is Swedish, otherwise English.
pub fn sv() -> bool {
    static SV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SV.get_or_init(|| {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .is_some_and(|v| v.starts_with("sv"))
    })
}

pub fn tr(sv_text: &'static str, en_text: &'static str) -> &'static str {
    if sv() { sv_text } else { en_text }
}

/// A number with the language's decimal sign.
pub fn number(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    if sv() { s.replace('.', ",") } else { s }
}

/// "132 kB", "1,4 GB": decimal units.
pub fn size(bytes: u64) -> String {
    let units = ["B", "kB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 999.5 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let decimals = usize::from(unit >= 2 && value < 99.95);
    format!("{} {}", number(value, decimals), units[unit])
}

/// "1 låt", "12 låtar".
pub fn many(n: usize, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

/// "3:07", "1:02:45".
pub fn clock(seconds: f64) -> String {
    let s = if seconds.is_finite() { seconds.max(0.0) as u64 } else { 0 };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// How long ago: "nyss", "5 min sedan", "3 h sedan", "2 dagar sedan".
pub fn ago(then: i64) -> String {
    let s = (now() - then).max(0);
    let (n, unit) = match s {
        0..45 => return tr("nyss", "just now").into(),
        45..3570 => ((s + 30) / 60, "min"),
        3570..82_800 => ((s + 1800) / 3600, "h"),
        _ => {
            let days = ((s + 43_200) / 86_400).max(1);
            (days, if days == 1 { tr("dag", "day") } else { tr("dagar", "days") })
        }
    };
    if sv() { format!("{n} {unit} sedan") } else { format!("{n} {unit} ago") }
}

/// Year, month, day, hour, minute and second in the computer's time zone.
pub fn local(time: i64) -> (i64, u32, u32, u32, u32, u32) {
    let offset = zone(time);
    let t = time + offset;
    let z = t.div_euclid(86_400) + 719_468;
    let rest = t.rem_euclid(86_400);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let day = doy - (153 * mp + 2) / 5 + 1;
    (
        yoe + era * 400 + i64::from(month <= 2),
        month as u32,
        day as u32,
        (rest / 3600) as u32,
        (rest / 60 % 60) as u32,
        (rest % 60) as u32,
    )
}

/// Seconds east of UTC at this time, as the C library says.
fn zone(time: i64) -> i64 {
    // SAFETY: localtime_r writes only to `tm`, which it is given whole.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = time as libc::time_t;
        if libc::localtime_r(&t, &mut tm).is_null() { 0 } else { tm.tm_gmtoff }
    }
}

/// "22 december 2026, 14:53".
pub fn date_time(time: i64) -> String {
    const SV: [&str; 12] = ["januari", "februari", "mars", "april", "maj", "juni", "juli",
                            "augusti", "september", "oktober", "november", "december"];
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July",
                            "August", "September", "October", "November", "December"];
    let (y, m, d, h, min, _) = local(time);
    let month = if sv() { SV } else { EN }[m as usize - 1];
    format!("{d} {month} {y}, {h:02}:{min:02}")
}

/// For searching: lower case and without accents, so that "ångström" is
/// found with "angstrom". Every letter becomes exactly one letter.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' | 'æ' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì'..='ï' | 'ī' | 'ı' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ś' | 'š' | 'ş' => 's',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            'ł' => 'l',
            'ř' => 'r',
            c => c,
        })
        .collect()
}

/// To sort by: as [`fold`], but Swedish has å, ä and ö after z.
pub fn order(s: &str) -> String {
    let swedish = sv();
    let whole = |c: char| match c {
        'å' if swedish => "~a".into(),
        'ä' | 'æ' if swedish => "~b".into(),
        'ö' | 'ø' if swedish => "~c".into(),
        c => fold(c.encode_utf8(&mut [0; 4])),
    };
    s.trim_start().chars().flat_map(char::to_lowercase).map(whole).collect()
}

/// Every word of the search is somewhere in the text.
/// Both must have gone through [`fold`].
pub fn found(folded: &str, search: &str) -> bool {
    search.split_whitespace().all(|w| folded.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swedish_order() {
        let mut names = vec!["Östen", "Zeb", "Åsa", "Éva", "Adam", "Ärla"];
        names.sort_by_cached_key(|n| order(n));
        if sv() {
            assert_eq!(names, ["Adam", "Éva", "Zeb", "Åsa", "Ärla", "Östen"]);
        } else {
            assert_eq!(names, ["Adam", "Ärla", "Åsa", "Éva", "Östen", "Zeb"]);
        }
    }

    // The tests run in either language.
    fn plain(s: String) -> String {
        s.replace(',', ".")
    }

    #[test]
    fn sizes_and_clocks() {
        assert_eq!(plain(size(0)), "0 B");
        assert_eq!(plain(size(1_250_000)), "1.2 MB");
        assert_eq!(plain(size(132_600_000)), "133 MB");
        assert_eq!(clock(0.4), "0:00");
        assert_eq!(clock(187.9), "3:07");
        assert_eq!(clock(3765.0), "1:02:45");
        assert_eq!(clock(f64::NAN), "0:00");
    }

    #[test]
    fn dates() {
        // Whatever zone the test runs in: noon UTC is the same day in most.
        let (y, m, d, ..) = local(1_797_854_400);
        assert_eq!((y, m), (2026, 12));
        assert!((21..=22).contains(&d));
        assert!(date_time(1_797_854_400).contains("2026"));
    }

    #[test]
    fn searching() {
        assert_eq!(fold("Räksmörgås ÉCOLE"), "raksmorgas ecole");
        assert!(found(&fold("Kvitto från Åhléns"), &fold("ahlens KVITTO")));
        assert!(!found(&fold("Kvitto"), &fold("kvitto ica")));
        assert!(found("allt", ""));
    }
}
