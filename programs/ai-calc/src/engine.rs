//! What is written becomes something fend can calculate, and its answer
//! something to read. fend (fend-core) does the arithmetic, with exact numbers and
//! units; this adds Swedish words and numbers, percent as on a pocket
//! calculator, and answers in the units one uses here.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use ai_shared::words::fold;
use fend_core::{Context, CustomUnitAttribute, ExchangeRateFnV2, ExchangeRateFnV2Options, Interrupt};

/// How many of each currency a euro is.
pub type Rates = BTreeMap<String, f64>;

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// To show: "≈ 1 234,57 kr".
    pub text: String,
    /// To copy or calculate on with: "1234,57".
    pub plain: String,
    /// Rates were used.
    pub money: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// Not finished, or not something to calculate.
    Nothing,
    /// The rates are needed and there are none.
    NoRates,
    TooLong,
    Wrong(String),
}

struct Deadline(Instant);

impl Interrupt for Deadline {
    fn should_interrupt(&self) -> bool {
        Instant::now() > self.0
    }
}

/// Answers fend's questions about rates.
struct Bank {
    rates: Rates,
    /// One currency by itself needs no rate: 3 * 45 kr.
    alone: bool,
}

impl ExchangeRateFnV2 for Bank {
    fn relative_to_base_currency(
        &self, name: &str, _: &ExchangeRateFnV2Options,
    ) -> Result<f64, Box<dyn std::error::Error + Send + Sync + 'static>> {
        let rate = if name == "EUR" { Some(1.0) } else { self.rates.get(name).copied() };
        rate.or(self.alone.then_some(1.0)).ok_or_else(|| format!("no rate for {name}").into())
    }
}

/// Units that fend lacks, or means something else by. Name, definition.
const OWN: &[(&str, &str)] = &[
    ("mil", "10 kilometers"),
    ("tum", "1 inch"),
    ("msk", "15 milliliters"),
    ("tsk", "5 milliliters"),
    ("krm", "1 milliliter"),
    ("kkp", "150 milliliters"),
    ("hk", "735.49875 watts"),
    ("tunnland", "4936.4 meters^2"),
    ("ton", "1000 kilograms"),
    ("hg", "100 grams"),
    ("dygn", "24 hours"),
    ("kvm", "1 meter^2"),
    ("kbm", "1 meter^3"),
    ("mm2", "1 millimeter^2"),
    ("cm2", "1 centimeter^2"),
];

/// Swedish words, without accents, and what fend calls them.
const WORDS: &[(&str, &str)] = &[
    ("till", "to"), ("i", "to"), ("som", "to"), ("av", "*"), ("of", "*"), ("ganger", "*"), ("x", "*"),
    ("delat", "/"), ("genom", "/"), ("med", ""), ("upphojt", "^"), ("roten", "sqrt"), ("ur", ""),
    ("procent", "%"), ("percent", "%"),
    ("sekund", "second"), ("sekunder", "seconds"), ("minut", "minute"), ("minuter", "minutes"),
    ("tim", "hours"), ("timme", "hour"), ("timmar", "hours"), ("dag", "day"), ("dagar", "days"),
    ("vecka", "week"), ("veckor", "weeks"), ("manad", "month"), ("manader", "months"), ("ar", "years"),
    ("millimeter", "mm"), ("centimeter", "cm"), ("decimeter", "dm"), ("kilometer", "km"),
    ("fot", "feet"), ("yards", "yards"), ("engelska", ""), ("miles", "miles"), ("sjomil", "nautical_miles"),
    ("ljusar", "light_years"), ("steg", "steps"),
    ("gram", "g"), ("kilo", "kg"), ("kilogram", "kg"), ("hekto", "hg"), ("milligram", "mg"), ("uns", "ounces"),
    ("skalpund", "pounds"), ("lbs", "lb"),
    ("liter", "l"), ("deciliter", "dl"), ("centiliter", "cl"), ("milliliter", "ml"),
    ("matsked", "msk"), ("matskedar", "msk"), ("tesked", "tsk"), ("teskedar", "tsk"), ("kryddmatt", "krm"),
    ("kaffekopp", "kkp"), ("kaffekoppar", "kkp"),
    ("kvadratmeter", "m^2"), ("kvadratkilometer", "km^2"), ("kubikmeter", "m^3"), ("m2", "m^2"), ("m3", "m^3"),
    ("km2", "km^2"), ("hektar", "hectares"), ("ha", "hectares"),
    ("hastkraft", "hk"), ("hastkrafter", "hk"), ("kalori", "kcal"), ("kalorier", "kcal"), ("kwh", "kWh"),
    ("kw", "kW"), ("knop", "knots"), ("grader", "celsius"), ("grad", "celsius"), ("°", "degrees"),
    ("°c", "celsius"), ("°f", "fahrenheit"), ("c", "celsius"), ("f", "fahrenheit"),
    ("kb", "kB"), ("mb", "MB"), ("gb", "GB"), ("tb", "TB"), ("mbit", "megabits"), ("gbit", "gigabits"),
    ("kr", "SEK"), ("krona", "SEK"), ("kronor", "SEK"), ("spann", "SEK"), ("svenska", ""),
    ("dollar", "USD"), ("dollars", "USD"), ("euro", "EUR"), ("euros", "EUR"), ("pund", "GBP"),
    ("yen", "JPY"), ("zloty", "PLN"), ("$", "USD"), ("€", "EUR"), ("£", "GBP"), ("¥", "JPY"),
    ("franc", "CHF"), ("dkr", "DKK"), ("nkr", "NOK"), ("rubel", "RUB"), ("lira", "TRY"), ("rand", "ZAR"),
    ("rupier", "INR"), ("yuan", "CNY"), ("won", "KRW"), ("mkr", "million SEK"), ("tkr", "thousand SEK"),
    ("miljon", "million"), ("miljoner", "million"),
];

/// How fend's names are written in an answer in Swedish.
const NAMES: &[(&str, &str)] = &[
    ("second", "sekund"), ("seconds", "sekunder"), ("minute", "minut"), ("minutes", "minuter"),
    ("hour", "timme"), ("hours", "timmar"), ("day", "dag"), ("days", "dagar"), ("week", "vecka"),
    ("weeks", "veckor"), ("month", "månad"), ("months", "månader"), ("year", "år"), ("years", "år"),
    ("inch", "tum"), ("inches", "tum"), ("foot", "fot"), ("feet", "fot"), ("mile", "engelsk mil"),
    ("miles", "engelska mil"), ("ounces", "uns"), ("pounds", "skålpund"), ("hectares", "hektar"),
    ("knots", "knop"), ("nautical_miles", "sjömil"), ("light_years", "ljusår"), ("degrees", "grader"),
    ("steps", "steg"), ("megabits", "Mbit"), ("gigabits", "Gbit"),
];

/// Where a lone amount goes when nobody has said: the units one uses here.
const HOME: &[(&str, &str)] = &[
    ("miles", "km"), ("mile", "km"), ("mi", "km"), ("inch", "cm"), ("inches", "cm"), ("tum", "cm"), ("feet", "m"),
    ("foot", "m"), ("ft", "m"), ("yard", "m"), ("yards", "m"), ("lb", "kg"), ("pounds", "kg"), ("pound", "kg"),
    ("oz", "g"), ("ounces", "g"), ("ounce", "g"), ("stone", "kg"), ("fahrenheit", "celsius"), ("gallons", "l"),
    ("gallon", "l"), ("cups", "dl"), ("mph", "km/h"), ("nautical_miles", "km"),
];

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(String),
    Word(String),
    Sign(char),
}

/// "1 250 000,50" and "1.250.000,50" are one number in Swedish, and
/// "1,250,000.50" in English.
fn number(s: &str, sv: bool) -> String {
    let s: String = s.chars().filter(|c| !matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\'')).collect();
    let (dots, commas) = (s.matches('.').count(), s.matches(',').count());
    let last = s.rfind(['.', ',']);
    match (dots, commas) {
        (0, 0) => s,
        // The last sign of two kinds is the decimal one.
        (1.., 1..) => {
            let at = last.unwrap_or_default();
            format!("{}.{}", s[..at].replace(['.', ','], ""), &s[at + 1..])
        }
        (0, 1) => {
            let three = s.len() - last.unwrap_or_default() == 4;
            if !sv && three && !s.starts_with("0,") { s.replace(',', "") } else { s.replace(',', ".") }
        }
        (1, 0) => s,
        _ => s.replace(['.', ','], ""),
    }
}

fn tokens(input: &str, sv: bool) -> Vec<Token> {
    let c: Vec<char> = input.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let part = |c: char| c.is_alphabetic() || matches!(c, '_' | '°' | '$' | '€' | '£' | '¥');
    while i < c.len() {
        if digit(i) || (matches!(c[i], '.' | ',') && digit(i + 1)) {
            let start = i;
            // 0x1f, 0b101
            if c[i] == '0' && matches!(c.get(i + 1), Some('x' | 'b' | 'o')) && c.get(i + 2).is_some_and(|c| c.is_ascii_hexdigit()) {
                i += 2;
                while c.get(i).is_some_and(char::is_ascii_hexdigit) {
                    i += 1;
                }
                out.push(Token::Number(c[start..i].iter().collect()));
                continue;
            }
            let mut before = 0;
            loop {
                if digit(i) {
                    i += 1;
                    before += 1;
                } else if matches!(c.get(i), Some('.' | ',')) && digit(i + 1) {
                    i += 1;
                    before = 0;
                } else if matches!(c.get(i), Some(' ' | '\u{a0}' | '\u{202f}' | '\''))
                    && before <= 3
                    && digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4)
                    && !c[start..i].contains(&',')
                {
                    // Three digits after a space belong to the number before.
                    i += 1;
                    before = 0;
                } else {
                    break;
                }
            }
            let mut n = number(&c[start..i].iter().collect::<String>(), sv);
            // 1e6, but not "2 euro"
            let sign = usize::from(matches!(c.get(i + 1), Some('-' | '+')));
            if matches!(c.get(i), Some('e' | 'E')) && digit(i + 1 + sign) {
                n.extend(&c[i..i + 1 + sign]);
                i += 1 + sign;
                while digit(i) {
                    n.push(c[i]);
                    i += 1;
                }
            }
            out.push(Token::Number(n));
        } else if part(c[i]) {
            let start = i;
            if matches!(c[i], '$' | '€' | '£' | '¥') {
                i += 1;
            } else {
                while i < c.len() && (part(c[i]) || (c[i].is_ascii_digit() && matches!(c[i], '2' | '3') && !digit(i + 1))) {
                    i += 1;
                }
            }
            out.push(Token::Word(c[start..i].iter().collect()));
        } else {
            let s = match c[i] {
                '×' | '·' | '⋅' | '∙' => '*',
                '÷' => '/',
                '−' | '–' | '—' => '-',
                '²' => { out.push(Token::Sign('^')); out.push(Token::Number("2".into())); i += 1; continue }
                '³' => { out.push(Token::Sign('^')); out.push(Token::Number("3".into())); i += 1; continue }
                '√' => { out.push(Token::Word("sqrt".into())); i += 1; continue }
                'π' => { out.push(Token::Word("pi".into())); i += 1; continue }
                c => c,
            };
            if !s.is_whitespace() {
                out.push(Token::Sign(s));
            }
            i += 1;
        }
    }
    out
}

pub fn is_currency(word: &str) -> bool {
    word.len() == 3 && word.chars().all(|c| c.is_ascii_uppercase())
}

/// Swedish words to fend's. A word fend may know itself is left as it is.
fn translate(list: Vec<Token>, sv: bool, rates: &Rates) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut crown = None;
    for t in list {
        let Token::Word(w) = t else {
            out.push(t);
            continue;
        };
        let plain = fold(&w);
        // "norska kronor"
        if let Some(c) = match plain.as_str() {
            "norska" | "norwegian" => Some("NOK"),
            "danska" | "danish" => Some("DKK"),
            "islandska" | "icelandic" => Some("ISK"),
            _ => None,
        } {
            crown = Some(c);
            continue;
        }
        if let Some(c) = crown.take()
            && matches!(plain.as_str(), "kr" | "krona" | "kronor" | "krone" | "kroner")
        {
            out.push(Token::Word(c.into()));
            continue;
        }
        let upper = plain.to_ascii_uppercase();
        if rates.contains_key(&upper) || matches!(upper.as_str(), "SEK" | "EUR" | "USD" | "GBP" | "NOK" | "DKK") {
            out.push(Token::Word(upper));
            continue;
        }
        // In English these are other things: "i", "x", "c" and so on are
        // only words here when the language is Swedish or they come after a
        // number.
        let after_number = matches!(out.last(), Some(Token::Number(_)) | Some(Token::Sign(')')));
        // Capitals say which unit it is: 5 MB and 5 Mb are not the same.
        let exact = !w.starts_with('°') && w.chars().any(char::is_uppercase) && w.chars().count() <= 3 && !matches!(w.as_str(), "KR" | "Kr" | "C" | "F");
        let known = WORDS.iter().find(|(s, _)| *s == plain || (s.starts_with('°') && *s == w.to_lowercase()));
        match known {
            Some((s, to)) if !exact && (sv || s.len() > 2 || after_number || !s.is_ascii()) => match *to {
                "" => {}
                "*" => out.push(Token::Sign('*')),
                "/" => out.push(Token::Sign('/')),
                "^" => out.push(Token::Sign('^')),
                "%" => out.push(Token::Sign('%')),
                "to" if out.last() == Some(&Token::Sign('^')) => {}
                // m^2 is a unit and a power
                to => match to.split_once('^') {
                    Some((unit, n)) => {
                        out.push(Token::Word(unit.into()));
                        out.push(Token::Sign('^'));
                        out.push(Token::Number(n.into()));
                    }
                    None => out.extend(to.split(' ').map(|w| Token::Word(w.into()))),
                },
            },
            _ => out.push(Token::Word(w)),
        }
    }
    // "$20" is "20 USD"
    let mut i = 0;
    while i + 1 < out.len() {
        let before = i.checked_sub(1).map(|i| &out[i]);
        if matches!(&out[i], Token::Word(w) if is_currency(w))
            && matches!(out[i + 1], Token::Number(_))
            && !matches!(before, Some(Token::Number(_)))
        {
            out.swap(i, i + 1);
            i += 1;
        }
        i += 1;
    }
    // "5 in" is inches, which would otherwise be read as the word "to".
    for i in 1..out.len() {
        if out[i] == Token::Word("in".into()) && matches!(out[i - 1], Token::Number(_)) {
            out[i] = Token::Word("inch".into());
        }
    }
    out
}

fn is_to(t: &Token) -> bool {
    matches!(t, Token::Word(w) if matches!(w.as_str(), "to" | "in" | "as"))
}

/// Where "to km" begins, if it does.
fn target(list: &[Token]) -> Option<usize> {
    (1..list.len().max(1) - usize::from(!list.is_empty())).rev().find(|i| is_to(&list[*i]))
}

fn join(list: &[Token]) -> String {
    let mut s = String::new();
    for t in list {
        match t {
            Token::Number(w) | Token::Word(w) => {
                if !s.is_empty() && !s.ends_with(['(', '^']) {
                    s.push(' ');
                }
                s.push_str(w);
            }
            Token::Sign(c @ ('+' | '-' | '*' | '/')) => {
                s.push(' ');
                s.push(*c);
            }
            Token::Sign(c) => s.push(*c),
        }
    }
    s.trim().to_string()
}

/// Percent as on a pocket calculator: "500 + 25 %" is 625, "20 % * 500" is 100.
fn percent(list: &[Token]) -> Vec<Token> {
    use Token::{Number, Sign};
    let mut list = list.to_vec();
    if let [head @ .., Sign(s @ ('+' | '-')), Number(n), Sign('%')] = list.as_slice()
        && !head.is_empty()
        && head.last() != Some(&Sign('%'))
    {
        let mut out = vec![Sign('(')];
        out.extend(percent(head));
        out.extend([Sign(')'), Sign('*'), Sign('('), Number("1".into()), Sign(*s), Number(n.clone()), Sign('/'),
                    Number("100".into()), Sign(')')]);
        return out;
    }
    let only = list.iter().all(|t| matches!(t, Number(_) | Sign('%' | '+' | '-')));
    if only {
        return list;
    }
    while let Some(i) = list.iter().position(|t| *t == Sign('%')) {
        if i == 0 || !matches!(list[i - 1], Number(_)) {
            break;
        }
        let Number(n) = list[i - 1].clone() else { break };
        list.splice(i - 1..=i, [Sign('('), Number(n), Sign('/'), Number("100".into()), Sign(')')]);
    }
    list
}

/// "5 km / 20 min": the second amount is one thing.
fn amounts(list: Vec<Token>) -> Vec<Token> {
    let mut out = Vec::with_capacity(list.len());
    let mut i = 0;
    while i < list.len() {
        let divides = out.last() == Some(&Token::Sign('/'));
        if divides
            && let (Token::Number(_), Some(Token::Word(w))) = (&list[i], list.get(i + 1))
            && !matches!(w.as_str(), "to" | "as")
        {
            out.extend([Token::Sign('('), list[i].clone(), list[i + 1].clone(), Token::Sign(')')]);
            i += 2;
        } else {
            out.push(list[i].clone());
            i += 1;
        }
    }
    out
}

pub struct Engine {
    pub sv: bool,
    pub rates: Rates,
    /// The currency that amounts are shown in when nothing else is said.
    pub home: &'static str,
    pub wait: Duration,
}

impl Engine {
    pub fn new(sv: bool, rates: Rates, wait: Duration) -> Self {
        Self { sv, rates, home: if sv { "SEK" } else { "EUR" }, wait }
    }

    fn evaluate(&self, s: &str, alone: bool) -> Result<String, String> {
        let mut c = Context::new();
        c.disable_rng();
        for (name, is) in OWN.iter().copied() {
            c.define_custom_unit_v1(name, name, is, &CustomUnitAttribute::None);
        }
        c.set_exchange_rate_handler_v2(Bank { rates: self.rates.clone(), alone });
        let deadline = Deadline(Instant::now() + self.wait);
        fend_core::evaluate_with_interrupt(s, &mut c, &deadline).map(|r| r.get_main_result().to_string())
    }

    pub fn answer(&self, input: &str) -> Result<Answer, Problem> {
        let input = input.trim().trim_start_matches('=').trim_end_matches(['=', '?']).trim();
        if input.is_empty() || input.len() > 1000 {
            return Err(Problem::Nothing);
        }
        let list = translate(tokens(input, self.sv), self.sv, &self.rates);
        let at = target(&list);
        let (what, to) = list.split_at(at.unwrap_or(list.len()));
        let to = &to[usize::from(at.is_some())..];
        let what = amounts(percent(what));
        let expression = join(&what);
        let money: Vec<&str> = list
            .iter()
            .filter_map(|t| match t {
                Token::Word(w) if is_currency(w) && (self.rates.contains_key(w) || ["SEK", "EUR", "USD", "GBP", "NOK", "DKK"].contains(&w.as_str())) => Some(w.as_str()),
                _ => None,
            })
            .collect();
        let mut wanted = join(to);
        if at.is_none() {
            // A lone amount goes to the units one uses here.
            let last = match what.last() {
                Some(Token::Word(w)) => w.as_str(),
                _ => "",
            };
            if money.iter().any(|m| *m != self.home) {
                wanted = self.home.into();
            } else if let Some((_, to)) = HOME.iter().find(|(f, _)| *f == last)
                && matches!(what.as_slice(), [Token::Number(_), Token::Word(_)] | [Token::Sign('-'), Token::Number(_), Token::Word(_)])
            {
                wanted = (*to).into();
            }
        }
        let exchange = money.iter().any(|m| *m != money[0]) || (!money.is_empty() && is_currency(&wanted) && wanted != money[0]);
        if exchange && self.rates.is_empty() {
            return Err(Problem::NoRates);
        }
        // Nothing to say about "7" and "5 kg".
        if at.is_none() && wanted.is_empty() && !list.iter().any(|t| matches!(t, Token::Sign(s) if *s != '%' || list.len() > 2))
            && !list.iter().any(|t| matches!(t, Token::Word(w) if FUNCTIONS.contains(&w.as_str())))
            && list.iter().filter(|t| matches!(t, Token::Number(_))).count() < 2
        {
            return Err(Problem::Nothing);
        }
        let full = if wanted.is_empty() { expression } else { format!("({expression}) to {wanted}") };
        let result = self.evaluate(&full, !exchange).map_err(|e| match e.as_str() {
            "interrupted" => Problem::TooLong,
            e if e.contains("unknown identifier") || e.contains("expected") || e.contains("unexpected") => Problem::Nothing,
            e if e.contains("division by zero") => {
                Problem::Wrong(self.say("Det går inte att dela med noll", "Cannot divide by zero"))
            }
            e if e.contains("incompatible") => {
                Problem::Wrong(self.say("Enheterna går inte ihop", "The units do not go together"))
            }
            e => Problem::Wrong(e.to_string()),
        })?;
        let (text, plain) = self.write(&result, !money.is_empty());
        if text.is_empty() {
            return Err(Problem::Nothing);
        }
        Ok(Answer { text, plain, money: exchange })
    }

    fn say(&self, sv: &str, en: &str) -> String {
        if self.sv { sv } else { en }.to_string()
    }

    /// fend's answer, as it is written here.
    fn write(&self, result: &str, money: bool) -> (String, String) {
        let (mut about, rest) = match result.strip_prefix("approx. ") {
            Some(r) => (true, r),
            None => (false, result),
        };
        let end = rest
            .char_indices()
            .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*c == '-' && *i == 0)))
            .map_or(rest.len(), |(i, _)| i);
        let (n, unit) = rest.split_at(end);
        let unit = unit.trim();
        if n.is_empty() || n.parse::<f64>().is_err() || unit.starts_with(|c: char| c == 'x' || c == '/' && unit[1..].starts_with(|c: char| c.is_ascii_digit())) {
            // Something else: a hexadecimal number, true, a date
            return (result.to_string(), rest.to_string());
        }
        let currency = unit.split([' ', '/']).any(is_currency) && money;
        let short = if currency { fixed(n, 2) } else { significant(n, 10) };
        // Money is always rounded; that need not be said.
        about = (about || trimmed(&short) != trimmed(n)) && !currency;
        let short = if currency && short.ends_with(".00") { short[..short.len() - 3].to_string() } else { short };
        let unit = self.unit(unit, short == "1");
        let shown = self.grouped(&short);
        let space = if unit.is_empty() || matches!(unit.as_str(), "°" | "'" | "\"") { "" } else { "\u{a0}" };
        let text = format!("{}{shown}{space}{unit}", if about { "≈ " } else { "" });
        let plain = if self.sv { short.replace('.', ",") } else { short };
        (text, plain)
    }

    fn unit(&self, unit: &str, one: bool) -> String {
        let unit = unit.replace(" / ", "/").replace("^2", "²").replace("^3", "³");
        let word = |w: &str| -> String {
            match w {
                "SEK" if self.sv => return "kr".into(),
                "celsius" => return "°C".into(),
                "fahrenheit" => return "°F".into(),
                _ => {}
            }
            if !self.sv {
                return w.to_string();
            }
            let singular = w.strip_suffix('s').filter(|_| one);
            let name = singular.and_then(|s| NAMES.iter().find(|(e, _)| *e == s)).or_else(|| NAMES.iter().find(|(e, _)| *e == w));
            name.map_or(w.to_string(), |(_, s)| s.to_string())
        };
        unit.split(' ').map(|p| p.split('/').map(word).collect::<Vec<_>>().join("/")).collect::<Vec<_>>().join(" ")
    }

    /// 1 234 567,89 or 1,234,567.89
    fn grouped(&self, n: &str) -> String {
        let (sign, n) = n.strip_prefix('-').map_or(("", n), |n| ("−", n));
        let (whole, part) = n.split_once('.').map_or((n, None), |(w, p)| (w, Some(p)));
        let mut out = String::from(sign);
        for (i, c) in whole.chars().enumerate() {
            // Four digits are read as easily together.
            if i > 0 && (whole.len() - i).is_multiple_of(3) && whole.len() > 4 {
                out.push(if self.sv { '\u{a0}' } else { ',' });
            }
            out.push(c);
        }
        if let Some(p) = part {
            out.push(if self.sv { ',' } else { '.' });
            out.push_str(p);
        }
        out
    }
}

const FUNCTIONS: &[&str] = &["sqrt", "cbrt", "sin", "cos", "tan", "asin", "acos", "atan", "ln", "log", "log2", "log10",
                               "exp", "abs", "pi", "e"];

/// So many decimals, rounded, on the digits themselves: no digits are lost
/// on the way through a float.
fn fixed(n: &str, decimals: usize) -> String {
    let (sign, n) = n.strip_prefix('-').map_or(("", n), |n| ("-", n));
    let (whole, part) = n.split_once('.').unwrap_or((n, ""));
    let mut digits: Vec<u8> = whole.bytes().chain(part.bytes().chain(std::iter::repeat(b'0')).take(decimals)).collect();
    if part.as_bytes().get(decimals).is_some_and(|d| *d >= b'5') {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let at = digits.len() - decimals;
    let text = String::from_utf8(digits).unwrap_or_default();
    let zero = text.bytes().all(|b| b == b'0');
    let sign = if zero { "" } else { sign };
    if decimals == 0 { format!("{sign}{text}") } else { format!("{sign}{}.{}", &text[..at], &text[at..]) }
}

fn trimmed(n: &str) -> &str {
    if n.contains('.') { n.trim_end_matches('0').trim_end_matches('.') } else { n }
}

/// About so many digits that say something. Whole numbers are never cut.
fn significant(n: &str, digits: usize) -> String {
    let bare = n.trim_start_matches('-');
    let (whole, part) = bare.split_once('.').unwrap_or((bare, ""));
    let zeros = part.bytes().take_while(|b| *b == b'0').count();
    let decimals = if whole == "0" { zeros + digits.min(6) } else { digits.saturating_sub(whole.len()).min(8) };
    trimmed(&fixed(n, decimals.min(part.len()))).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(sv: bool) -> Engine {
        let rates = [("SEK", 11.0), ("USD", 1.1), ("GBP", 0.88), ("NOK", 10.0), ("JPY", 170.0)];
        Engine::new(sv, rates.map(|(c, r)| (c.to_string(), r)).into(), Duration::from_millis(400))
    }

    fn sv(s: &str) -> String {
        engine(true).answer(s).map_or_else(|e| format!("{e:?}"), |a| a.text.replace('\u{a0}', " "))
    }

    fn en(s: &str) -> String {
        engine(false).answer(s).map_or_else(|e| format!("{e:?}"), |a| a.text.replace('\u{a0}', " "))
    }

    #[test]
    fn arithmetic() {
        assert_eq!(sv("3,5 * 2"), "7");
        assert_eq!(sv("0,1+0,2"), "0,3");
        assert_eq!(sv("=1 250 000 / 4"), "312 500");
        assert_eq!(sv("1.250.000,50 + 1"), "1 250 001,5");
        assert_eq!(sv("1/3"), "≈ 0,333333");
        assert_eq!(sv("7 × 8 − 6 ÷ 2"), "53");
        assert_eq!(sv("roten ur 16"), "4");
        assert_eq!(sv("√2"), "≈ 1,41421356");
        assert_eq!(sv("2 upphöjt till 10"), "1024");
        assert_eq!(sv("2^100"), "1 267 650 600 228 229 401 496 703 205 376");
        assert_eq!(sv("3 - 10"), "−7");
        assert_eq!(en("1,250,000.5 * 2"), "2,500,001");
        assert_eq!(en("1,250 + 1"), "1251");
        assert_eq!(en("2,5 + 1"), "3.5");
        assert_eq!(sv("5!"), "120");
        assert_eq!(sv("0,000123 / 7"), "≈ 0,0000175714");
    }

    #[test]
    fn percent_as_on_a_pocket_calculator() {
        assert_eq!(sv("500 + 25%"), "625");
        assert_eq!(sv("1 299 kr - 30 %"), "909,30 kr");
        assert_eq!(sv("20% av 500"), "100");
        assert_eq!(sv("500 * 20%"), "100");
        assert_eq!(sv("20 procent av 80 kr"), "16 kr");
        assert_eq!(sv("5% + 3%"), "8 %");
    }

    #[test]
    fn units() {
        assert_eq!(sv("5 mil i km"), "50 km");
        assert_eq!(sv("120 km till mil"), "12 mil");
        assert_eq!(sv("3 dl i msk"), "20 msk");
        assert_eq!(sv("90 km/h i m/s"), "25 m/s");
        assert_eq!(sv("20 grader i fahrenheit"), "68 °F");
        assert_eq!(sv("70 °F"), "≈ 21,11111111 °C");
        assert_eq!(sv("-40 f i c"), "−40 °C");
        assert_eq!(sv("3 timmar 20 minuter i minuter"), "200 minuter");
        assert_eq!(sv("6 fot"), "1,8288 m");
        assert_eq!(sv("55 tum"), "139,7 cm");
        assert_eq!(sv("55 in to cm"), "139,7 cm");
        assert_eq!(sv("5 km / 20 min i km/h"), "15 km/h");
        assert_eq!(sv("45 m² i kvadratmeter"), "45 m²");
        assert_eq!(sv("2 ton i kg"), "2000 kg");
        assert_eq!(sv("150 hk i kW"), "110,3248125 kW");
        assert_eq!(sv("5 GB i MB"), "5000 MB");
        assert_eq!(sv("1 vecka i dagar"), "7 dagar");
        assert_eq!(en("5 miles"), "8.04672 km");
        assert_eq!(en("10 kg in lb"), "≈ 22.04622622 lbs");
        assert_eq!(sv("2 hg i gram"), "200 g");
    }

    #[test]
    fn money() {
        assert_eq!(sv("20 dollar"), "200 kr");
        assert_eq!(sv("$20 i euro"), "18,18 EUR");
        assert_eq!(sv("99 kr i norska kronor"), "90 NOK");
        assert_eq!(sv("20 usd + 10 eur"), "310 kr");
        assert_eq!(sv("3 * 45 kr"), "135 kr");
        assert_eq!(sv("100 yen i sek"), "6,47 kr");
        assert_eq!(en("£8"), "9.09 EUR");
        assert!(engine(true).answer("20 dollar").unwrap().money);
        assert!(!engine(true).answer("3 * 45 kr").unwrap().money);
        let poor = Engine::new(true, Rates::new(), Duration::from_millis(400));
        assert_eq!(poor.answer("20 usd i kr"), Err(Problem::NoRates));
        assert_eq!(poor.answer("20 kr * 3").unwrap().text, "60\u{a0}kr");
    }

    #[test]
    fn quiet_about_other_things() {
        for s in ["", "7", "7zip", "2 fast 2 furious", "5 kg", "hej", "3d", "1password", "(", "5 +", "12:30", "42 kr"] {
            assert_eq!(engine(true).answer(s), Err(Problem::Nothing), "{s}");
        }
        assert!(matches!(engine(true).answer("5 kg + 3 m"), Err(Problem::Wrong(_))));
        assert!(matches!(engine(true).answer("1/0"), Err(Problem::Wrong(_))));
    }

    #[test]
    fn stops_in_time() {
        let start = Instant::now();
        assert_eq!(engine(true).answer("9^9^9^9"), Err(Problem::TooLong));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn to_copy() {
        assert_eq!(engine(true).answer("2500,5 * 1000").unwrap().plain, "2500500");
        assert_eq!(engine(true).answer("7 / 2").unwrap().plain, "3,5");
        assert_eq!(engine(false).answer("7 / 2").unwrap().plain, "3.5");
    }

    #[test]
    fn rounding() {
        assert_eq!(fixed("9.995", 2), "10.00");
        assert_eq!(fixed("-0.001", 2), "0.00");
        assert_eq!(fixed("12", 2), "12.00");
        assert_eq!(significant("0.0000175714285714", 10), "0.0000175714");
    }
}
