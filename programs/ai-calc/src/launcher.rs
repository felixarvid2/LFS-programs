//! The plugin in COSMIC's launcher (pop-launcher). It starts once and is
//! spoken to with one JSON value on each line:
//!
//!   launcher -> plugin   {"Search": "5 mil i km"}, {"Activate": 0}, "Interrupt", "Exit" …
//!   plugin -> launcher   {"Append": {…}}, "Finished", "Clear", "Close", {"Fill": "…"}
//!
//! Enter copies the answer, Tab puts it in the field to calculate on.

use std::{
    io::{self, BufRead, Write},
    sync::{Arc, Mutex},
    time::Duration,
};

use ai_shared::{clip, words::{sv, tr}};
use serde_json::{Value, json};

use crate::{
    engine::{Answer, Engine, Problem},
    rates::{self, Saved},
};

struct Now {
    saved: Saved,
    query: String,
    answer: Option<Answer>,
    fetching: bool,
}

pub struct Plugin<W> {
    now: Arc<Mutex<Now>>,
    out: Arc<Mutex<W>>,
    fetch: fn() -> Result<Saved, String>,
    copy: fn(&str) -> Result<(), String>,
}

impl<W> Clone for Plugin<W> {
    fn clone(&self) -> Self {
        Self { now: self.now.clone(), out: self.out.clone(), fetch: self.fetch, copy: self.copy }
    }
}

fn send(out: &mut impl Write, v: &Value) {
    let _ = writeln!(out, "{v}").and_then(|()| out.flush());
}

fn result(name: &str, description: &str) -> Value {
    json!({"Append": {"id": 0, "name": name, "description": description, "icon": {"Name": "lfs.ainative.Calc"}}})
}

impl<W: Write + Send + 'static> Plugin<W> {
    pub fn new(out: W, saved: Saved, fetch: fn() -> Result<Saved, String>, copy: fn(&str) -> Result<(), String>) -> Self {
        let now = Now { saved, query: String::new(), answer: None, fetching: false };
        Self { now: Arc::new(Mutex::new(now)), out: Arc::new(Mutex::new(out)), fetch, copy }
    }

    /// Returns false when it is time to go.
    pub fn handle(&self, request: &Value) -> bool {
        if request == "Exit" {
            return false;
        }
        if let Some(q) = request.get("Search").and_then(Value::as_str) {
            self.now().query = q.to_string();
            self.search(true);
        } else if request.get("Activate").is_some() {
            let answer = self.now().answer.clone();
            if let Some(a) = answer {
                let mut out = self.out();
                match (self.copy)(&a.plain) {
                    Ok(()) => send(&mut *out, &json!("Close")),
                    // Without a clipboard the answer can at least be calculated on.
                    Err(_) => send(&mut *out, &json!({"Fill": format!("= {}", a.plain)})),
                }
            }
        } else if request.get("Complete").is_some() {
            let answer = self.now().answer.clone();
            if let Some(a) = answer {
                send(&mut *self.out(), &json!({"Fill": format!("= {}", a.plain)}));
            }
        }
        true
    }

    fn now(&self) -> std::sync::MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn out(&self) -> std::sync::MutexGuard<'_, W> {
        self.out.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn search(&self, may_fetch: bool) {
        let mut now = self.now();
        let engine = Engine::new(sv(), now.saved.rates.clone(), Duration::from_millis(300));
        let found = engine.answer(&now.query);
        let money = match &found {
            Ok(a) => a.money,
            Err(p) => *p == Problem::NoRates,
        };
        let help = tr("Enter kopierar · Tab räknar vidare", "Enter copies · Tab calculates on");
        let shown = match &found {
            Ok(a) if a.money => {
                Some(result(&a.text, &format!("{} {}  ·  {help}", tr("ECB:s kurser", "ECB rates"), now.saved.day)))
            }
            Ok(a) => Some(result(&a.text, help)),
            Err(Problem::NoRates) if now.saved.tried == 0 || may_fetch && now.saved.old() || now.fetching => {
                Some(result(tr("Hämtar växelkurser…", "Fetching exchange rates…"), ""))
            }
            Err(Problem::NoRates) => Some(result(tr("Växelkurserna gick inte att hämta", "Could not fetch the exchange rates"), "")),
            // Half-written calculations are no mistakes, unless one has
            // asked with an equals sign.
            Err(Problem::Wrong(why)) if now.query.trim_start().starts_with('=') => Some(result(why, "")),
            Err(Problem::TooLong) => Some(result(tr("Det tar för lång tid att räkna ut", "It takes too long to calculate"), "")),
            _ => None,
        };
        now.answer = found.ok();
        {
            let mut out = self.out();
            if !may_fetch {
                // This was shown before, with the old rates or none.
                send(&mut *out, &json!("Clear"));
            }
            if let Some(r) = shown {
                send(&mut *out, &r);
            }
            send(&mut *out, &json!("Finished"));
        }
        if money && may_fetch && !now.fetching && now.saved.old() {
            now.fetching = true;
            let (me, query) = (self.clone(), now.query.clone());
            std::thread::spawn(move || {
                let got = (me.fetch)();
                let mut now = me.now();
                now.fetching = false;
                match got {
                    Ok(s) => now.saved = s,
                    Err(_) => now.saved.tried = ai_shared::words::now(),
                }
                // Something else may have been written while it was fetched.
                let same = now.query == query || now.query.starts_with(&query);
                drop(now);
                if same {
                    me.search(false);
                }
            });
        }
    }
}

pub fn main() {
    let copy = |s: &str| clip::copy(&clip::text(s));
    let plugin = Plugin::new(io::stdout(), rates::saved(), rates::fetch, copy);
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if let Ok(request) = serde_json::from_str::<Value>(&line)
            && !plugin.handle(&request)
        {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(saved: Saved, fetch: fn() -> Result<Saved, String>) -> Plugin<Vec<u8>> {
        Plugin::new(Vec::new(), saved, fetch, |s| if s == "8" { Err("no".into()) } else { Ok(()) })
    }

    fn said(p: &Plugin<Vec<u8>>) -> Vec<Value> {
        let bytes = std::mem::take(&mut *p.out());
        String::from_utf8(bytes).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn some_rates() -> Saved {
        let rates = [("SEK", 11.0), ("USD", 1.1)].map(|(c, r)| (c.to_string(), r)).into();
        Saved { day: "2026-12-22".into(), fetched: ai_shared::words::now(), tried: 0, rates }
    }

    #[test]
    fn answers_and_copies() {
        let p = plugin(some_rates(), || panic!("no need to fetch"));
        assert!(p.handle(&json!({"Search": "= 3.5 * 2"})));
        let out = said(&p);
        assert_eq!(out[0]["Append"]["name"], "7");
        assert_eq!(out[1], "Finished");
        p.handle(&json!({"Activate": 0}));
        assert_eq!(said(&p), [json!("Close")]);
        p.handle(&json!({"Complete": 0}));
        assert_eq!(said(&p), [json!({"Fill": "= 7"})]);
        p.handle(&json!({"Search": "4*2"}));
        said(&p);
        // No clipboard
        p.handle(&json!({"Activate": 0}));
        assert_eq!(said(&p), [json!({"Fill": "= 8"})]);
        assert!(!p.handle(&json!("Exit")));
    }

    #[test]
    fn quiet_when_it_is_no_calculation() {
        let p = plugin(some_rates(), || panic!("no need to fetch"));
        for q in ["7zip", "1", "5 kg + 3 m"] {
            p.handle(&json!({"Search": q}));
            assert_eq!(said(&p), [json!("Finished")], "{q}");
            p.handle(&json!({"Activate": 0}));
            assert!(said(&p).is_empty());
        }
        p.handle(&json!({"Search": "= 5 kg + 3 m"}));
        assert_eq!(said(&p).len(), 2);
    }

    #[test]
    fn fetches_rates_the_first_time() {
        let p = plugin(Saved::default(), || Ok(some_rates()));
        p.handle(&json!({"Search": "20 usd to sek"}));
        for _ in 0..200 {
            if !p.now().fetching && p.now().answer.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let out = said(&p);
        assert_eq!(out.len(), 5, "{out:?}");
        assert_eq!(out[2], "Clear");
        assert!(out[3]["Append"]["name"].as_str().unwrap().starts_with("200"));
    }

    #[test]
    fn the_file_the_launcher_reads() {
        let ron = include_str!("../data/plugin.ron");
        assert!(ron.contains("name: \"Calculator with unit conversion (uses Qalculate! expressions)\""));
        assert!(ron.contains("/usr/bin/ai-calc-launcher"));
    }
}
