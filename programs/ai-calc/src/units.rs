//! The kinds of units on the page that converts, and what is in each.

use ai_shared::words::{sv, tr};

use crate::engine::Rates;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Money,
    Length,
    Weight,
    Volume,
    Heat,
    Speed,
    Area,
    Time,
    Data,
    Energy,
    Power,
}

/// What the engine calls it, and its name in Swedish and English.
pub type Unit = (String, String);

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Money, Kind::Length, Kind::Weight, Kind::Volume, Kind::Heat, Kind::Speed, Kind::Area, Kind::Time,
        Kind::Data, Kind::Energy, Kind::Power,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Kind::Money => tr("Valuta", "Money"),
            Kind::Length => tr("Längd", "Length"),
            Kind::Weight => tr("Vikt", "Weight"),
            Kind::Volume => tr("Volym", "Volume"),
            Kind::Heat => tr("Temperatur", "Temperature"),
            Kind::Speed => tr("Fart", "Speed"),
            Kind::Area => tr("Yta", "Area"),
            Kind::Time => tr("Tid", "Time"),
            Kind::Data => tr("Data", "Data"),
            Kind::Energy => tr("Energi", "Energy"),
            Kind::Power => tr("Effekt", "Power"),
        }
    }

    pub fn units(self, rates: &Rates) -> Vec<Unit> {
        let list: &[(&str, &str, &str)] = match self {
            Kind::Money => return money(rates),
            Kind::Length => &[
                ("m", "meter", "metres"), ("km", "kilometer", "kilometres"), ("mil", "mil", "Swedish miles"),
                ("cm", "centimeter", "centimetres"), ("mm", "millimeter", "millimetres"), ("inches", "tum", "inches"),
                ("feet", "fot", "feet"), ("yards", "yard", "yards"), ("miles", "engelska mil", "miles"),
                ("nautical_miles", "sjömil", "nautical miles"),
            ],
            Kind::Weight => &[
                ("kg", "kilo", "kilograms"), ("g", "gram", "grams"), ("hg", "hekto", "hectograms"),
                ("mg", "milligram", "milligrams"), ("ton", "ton", "tonnes"), ("lb", "engelska pund", "pounds"),
                ("ounces", "uns", "ounces"), ("stone", "stone", "stone"),
            ],
            Kind::Volume => &[
                ("dl", "deciliter", "decilitres"), ("l", "liter", "litres"), ("cl", "centiliter", "centilitres"),
                ("ml", "milliliter", "millilitres"), ("msk", "matskedar", "tablespoons (15 ml)"),
                ("tsk", "teskedar", "teaspoons (5 ml)"), ("krm", "kryddmått", "pinches (1 ml)"),
                ("cups", "amerikanska koppar", "cups"), ("gallons", "amerikanska gallon", "gallons"),
                ("floz", "amerikanska fluid ounces", "fluid ounces"), ("kbm", "kubikmeter", "cubic metres"),
            ],
            Kind::Heat => &[("celsius", "Celsius", "Celsius"), ("fahrenheit", "Fahrenheit", "Fahrenheit"), ("kelvin", "Kelvin", "Kelvin")],
            Kind::Speed => &[
                ("km/h", "kilometer i timmen", "kilometres per hour"), ("m/s", "meter per sekund", "metres per second"),
                ("mph", "engelska mil i timmen", "miles per hour"), ("knots", "knop", "knots"),
            ],
            Kind::Area => &[
                ("kvm", "kvadratmeter", "square metres"), ("hectares", "hektar", "hectares"),
                ("km^2", "kvadratkilometer", "square kilometres"), ("tunnland", "tunnland", "tunnland"),
                ("ft^2", "kvadratfot", "square feet"), ("acres", "acre", "acres"),
            ],
            Kind::Time => &[
                ("minutes", "minuter", "minutes"), ("seconds", "sekunder", "seconds"), ("hours", "timmar", "hours"),
                ("days", "dagar", "days"), ("weeks", "veckor", "weeks"), ("months", "månader", "months"),
                ("years", "år", "years"),
            ],
            Kind::Data => &[
                ("GB", "gigabyte", "gigabytes"), ("MB", "megabyte", "megabytes"), ("kB", "kilobyte", "kilobytes"),
                ("TB", "terabyte", "terabytes"), ("GiB", "gibibyte", "gibibytes"), ("MiB", "mebibyte", "mebibytes"),
                ("megabits", "megabit", "megabits"), ("gigabits", "gigabit", "gigabits"),
            ],
            Kind::Energy => &[
                ("kWh", "kilowattimmar", "kilowatt-hours"), ("kcal", "kilokalorier", "kilocalories"),
                ("kJ", "kilojoule", "kilojoules"), ("MJ", "megajoule", "megajoules"), ("Wh", "wattimmar", "watt-hours"),
            ],
            Kind::Power => &[("kW", "kilowatt", "kilowatts"), ("hk", "hästkrafter", "metric horsepower"), ("W", "watt", "watts"), ("hp", "engelska hästkrafter", "horsepower")],
        };
        list.iter().map(|(unit, s, e)| (unit.to_string(), if sv() { s } else { e }.to_string())).collect()
    }
}

/// The ones nearby first, then the rest from A.
fn money(rates: &Rates) -> Vec<Unit> {
    let first = ["SEK", "EUR", "USD", "GBP", "NOK", "DKK"];
    let rest = rates.keys().map(String::as_str).filter(|c| !first.contains(c));
    first.into_iter().chain(rest).map(|c| (c.to_string(), currency(c).to_string())).collect()
}

fn currency(code: &str) -> &str {
    let names: &[(&str, &str, &str)] = &[
        ("SEK", "svenska kronor", "Swedish kronor"), ("EUR", "euro", "euros"), ("USD", "amerikanska dollar", "US dollars"),
        ("GBP", "brittiska pund", "British pounds"), ("NOK", "norska kronor", "Norwegian kroner"),
        ("DKK", "danska kronor", "Danish kroner"), ("AUD", "australiska dollar", "Australian dollars"),
        ("BGN", "bulgariska lev", "Bulgarian leva"), ("BRL", "brasilianska real", "Brazilian reais"),
        ("CAD", "kanadensiska dollar", "Canadian dollars"), ("CHF", "schweiziska franc", "Swiss francs"),
        ("CNY", "kinesiska yuan", "Chinese yuan"), ("CZK", "tjeckiska koruna", "Czech koruny"),
        ("HKD", "Hongkongdollar", "Hong Kong dollars"), ("HUF", "ungerska forint", "Hungarian forints"),
        ("IDR", "indonesiska rupier", "Indonesian rupiah"), ("ILS", "israeliska shekel", "Israeli shekels"),
        ("INR", "indiska rupier", "Indian rupees"), ("ISK", "isländska kronor", "Icelandic krónur"),
        ("JPY", "japanska yen", "Japanese yen"), ("KRW", "sydkoreanska won", "South Korean won"),
        ("MXN", "mexikanska pesos", "Mexican pesos"), ("MYR", "malaysiska ringgit", "Malaysian ringgit"),
        ("NZD", "nyzeeländska dollar", "New Zealand dollars"), ("PHP", "filippinska pesos", "Philippine pesos"),
        ("PLN", "polska zloty", "Polish złoty"), ("RON", "rumänska leu", "Romanian lei"),
        ("SGD", "singaporianska dollar", "Singapore dollars"), ("THB", "thailändska baht", "Thai baht"),
        ("TRY", "turkiska lira", "Turkish liras"), ("ZAR", "sydafrikanska rand", "South African rand"),
    ];
    names.iter().find(|(c, ..)| *c == code).map_or(code, |(_, s, e)| if sv() { s } else { e })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    #[test]
    fn every_unit_becomes_every_other() {
        let rates: Rates = [("SEK", 11.0), ("USD", 1.1), ("GBP", 0.9), ("NOK", 11.5), ("DKK", 7.4), ("ISK", 140.0)]
            .map(|(c, r)| (c.to_string(), r)).into();
        for sv in [true, false] {
            let e = Engine::new(sv, rates.clone(), std::time::Duration::from_secs(2));
            for k in Kind::ALL {
                let units = k.units(&rates);
                for (from, _) in &units {
                    let to = &units[usize::from(units[0].0 == *from)].0;
                    for (a, b) in [(from, to), (to, from)] {
                        let r = e.answer(&format!("2 {a} to {b}"));
                        assert!(r.is_ok(), "2 {a} to {b} (sv: {sv}): {r:?}");
                    }
                }
            }
        }
    }
}
