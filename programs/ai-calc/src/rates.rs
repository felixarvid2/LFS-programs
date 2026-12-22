//! Exchange rates from the European Central Bank: about thirty currencies,
//! new every working day at about four in the afternoon. The last ones are
//! kept, so that the calculator also works without a network.

use std::{path::PathBuf, process::Command};

use ai_shared::{files, words::now};
use serde::{Deserialize, Serialize};

use crate::engine::Rates;

const URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
/// Asked for again after this many seconds, when an amount is converted.
const OLD: i64 = 8 * 3600;
/// After a failure it is not asked for again until this long has passed.
const PAUSE: i64 = 5 * 60;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    /// The day they are for: "2026-12-22".
    pub day: String,
    /// When they were fetched.
    pub fetched: i64,
    /// When they were asked for, whether there was an answer or not.
    #[serde(default)]
    pub tried: i64,
    pub rates: Rates,
}

fn path() -> PathBuf {
    files::cache_dir().join("ai-calc/rates.json")
}

pub fn saved() -> Saved {
    files::load(&path())
}

impl Saved {
    pub fn old(&self) -> bool {
        let t = now();
        t - self.fetched > OLD && t - self.tried > PAUSE
    }
}

/// Fetch the rates and keep them. Takes a second or so; at most ten.
pub fn fetch() -> Result<Saved, String> {
    let mut last = saved();
    last.tried = now();
    let got = download().and_then(|xml| parse(&xml).ok_or_else(|| "strange answer from the ECB".to_string()));
    let answer = got.map(|(day, rates)| {
        last = Saved { day, fetched: now(), tried: now(), rates };
        last.clone()
    });
    if let Err(e) = files::save(&path(), &last) {
        eprintln!("ai-calc: {}: {e}", path().display());
    }
    answer
}

fn download() -> Result<String, String> {
    let out = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--location", "--proto", "=https", "--max-time", "10",
               "--max-filesize", "1000000", "--", URL])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

/// `<Cube time='2026-12-22'><Cube currency='USD' rate='1.0690'/>…`
fn parse(xml: &str) -> Option<(String, Rates)> {
    fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
        let rest = &tag[tag.find(&format!("{name}="))? + name.len() + 1..];
        let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        rest[1..].split(quote).next()
    }
    let mut day = None;
    let mut rates = Rates::new();
    for tag in xml.split('<').filter(|t| t.starts_with("Cube")) {
        if let Some(t) = value(tag, "time") {
            day = Some(t.to_string());
        }
        if let (Some(c), Some(r)) = (value(tag, "currency"), value(tag, "rate"))
            && let Ok(r) = r.parse::<f64>()
            && r.is_finite() && r > 0.0
            && c.len() == 3 && c.chars().all(|c| c.is_ascii_uppercase())
        {
            rates.insert(c.to_string(), r);
        }
    }
    // The day is shown: only what a date is made of.
    let day = day.filter(|d| d.len() == 10 && d.chars().all(|c| c.is_ascii_digit() || c == '-'))?;
    (rates.len() >= 10).then_some((day, rates))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_banks_file() {
        let codes = ["USD", "JPY", "CZK", "DKK", "GBP", "HUF", "PLN", "RON", "SEK", "CHF"];
        let cubes: String = codes.iter().map(|c| format!("<Cube currency='{c}' rate='2.5'/>")).collect();
        let xml = format!("<?xml version=\"1.0\"?><Cube><Cube time='2026-12-22'>{cubes}<Cube currency='bad' rate='1'/><Cube currency='XXX' rate='-1'/></Cube></Cube>");
        let (day, rates) = parse(&xml).unwrap();
        assert_eq!((day.as_str(), rates.len(), rates["SEK"]), ("2026-12-22", 10, 2.5));
        assert_eq!(parse("<html>captive portal</html>"), None);
        assert_eq!(parse(&xml.replace("2026-12-22", "<b>")), None);
    }
}
