//! Amounts of real money, and what a price in Robux comes to.

use std::fmt;

/// A currency, how it is written before an amount, and how many decimals it has.
///
/// Forints, yen and new Taiwan dollars are paid whole: no provider here takes parts of
/// one.
const CURRENCIES: [(&str, &str, u32); 24] = [
    ("AUD", "A$", 2),
    // Not `R$`, which players here would take for something else.
    ("BRL", "BRL ", 2),
    ("CAD", "CA$", 2),
    ("CHF", "CHF ", 2),
    ("CNY", "CN¥", 2),
    ("CZK", "CZK ", 2),
    ("DKK", "DKK ", 2),
    ("EUR", "€", 2),
    ("GBP", "£", 2),
    ("HKD", "HK$", 2),
    ("HUF", "HUF ", 0),
    ("ILS", "₪", 2),
    ("JPY", "¥", 0),
    ("MXN", "MX$", 2),
    ("MYR", "MYR ", 2),
    ("NOK", "NOK ", 2),
    ("NZD", "NZ$", 2),
    ("PHP", "₱", 2),
    ("PLN", "PLN ", 2),
    ("SEK", "SEK ", 2),
    ("SGD", "SGD ", 2),
    ("THB", "THB ", 2),
    ("TWD", "NT$", 0),
    ("USD", "$", 2),
];

/// The currency prices are in when a game names none.
pub const DEFAULT_CURRENCY: &str = "USD";

/// What one Robux is worth when a game does not say.
pub const DEFAULT_ROBUX: f64 = 0.01;

/// An amount of a currency, counted in its smallest part, as cents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Money {
    pub parts: u64,
    currency: usize,
}

impl Money {
    /// The codes of the currencies there are.
    pub fn currencies() -> impl Iterator<Item = &'static str> {
        CURRENCIES.iter().map(|(code, ..)| *code)
    }

    /// So many parts of a currency, by its code; `None` for a currency not known.
    pub fn new(parts: u64, currency: &str) -> Option<Money> {
        let currency = CURRENCIES.iter().position(|(code, ..)| *code == currency)?;
        Some(Money { parts, currency })
    }

    /// What so many Robux come to where one is worth `each`: rounded to the nearest part,
    /// and never nothing for something that has a price.
    pub fn of_robux(robux: u64, each: f64, currency: &str) -> Option<Money> {
        let none = Money::new(0, currency)?;
        if !(each.is_finite() && each > 0.0) {
            return None;
        }
        // A hair more, so that a half that a decimal cannot hold is not lost.
        let parts = robux as f64 * each * none.per_whole() as f64 + 1e-6;
        let parts = (parts.round() as u64).max(u64::from(robux > 0));
        Some(Money { parts, ..none })
    }

    /// An amount written with a point, as `3`, `3.0` or `3.00`.
    pub fn parse(amount: &str, currency: &str) -> Option<Money> {
        let none = Money::new(0, currency)?;
        let (whole, part) = amount.split_once('.').unwrap_or((amount, ""));
        let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        if whole.is_empty() || !digits(whole) || !digits(part) {
            return None;
        }
        let decimals = none.decimals() as usize;
        let (kept, more) = part.split_at(part.len().min(decimals));
        if more.bytes().any(|byte| byte != b'0') {
            return None;
        }
        let part: u64 = format!("{kept:0<decimals$}0").parse::<u64>().ok()? / 10;
        let parts = whole.parse::<u64>().ok()?.checked_mul(none.per_whole())?;
        let parts = parts.checked_add(part)?;
        Some(Money { parts, ..none })
    }

    /// The code of its currency, as `USD`.
    pub fn currency(self) -> &'static str {
        CURRENCIES[self.currency].0
    }

    fn decimals(self) -> u32 {
        CURRENCIES[self.currency].2
    }

    fn per_whole(self) -> u64 {
        10u64.pow(self.decimals())
    }

    /// The amount alone, as `3.00`.
    pub fn amount(self) -> String {
        let (whole, part) = (self.parts / self.per_whole(), self.parts % self.per_whole());
        match self.decimals() as usize {
            0 => whole.to_string(),
            decimals => format!("{whole}.{part:0decimals$}"),
        }
    }
}

/// As a player reads it: `$3.00`.
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", CURRENCIES[self.currency].1, self.amount())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(robux: u64, each: f64, currency: &str) -> String {
        Money::of_robux(robux, each, currency).unwrap().to_string()
    }

    #[test]
    fn robux_are_shown_as_money() {
        assert_eq!(shown(300, 0.01, "USD"), "$3.00");
        assert_eq!(shown(99, 0.0125, "USD"), "$1.24");
        assert_eq!(shown(1, 0.001, "USD"), "$0.01");
        assert_eq!(shown(0, 0.01, "USD"), "$0.00");
        assert_eq!(shown(50, 0.0101, "EUR"), "€0.51");
        assert_eq!(shown(300, 1.5, "JPY"), "¥450");
        assert_eq!(shown(1234567, 0.01, "SEK"), "SEK 12345.67");
        assert_eq!(Money::of_robux(3, 0.01, "XXX"), None);
        for each in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(Money::of_robux(3, each, "USD"), None);
        }
    }

    #[test]
    fn an_amount_is_read_as_it_is_written() {
        let read = |text: &str, currency| Money::parse(text, currency).map(|money| money.parts);
        assert_eq!(read("3.00", "USD"), Some(300));
        assert_eq!(read("3", "USD"), Some(300));
        assert_eq!(read("3.5", "USD"), Some(350));
        assert_eq!(read("450", "JPY"), Some(450));
        assert_eq!(read("450.00", "JPY"), Some(450));
        for wrong in [
            "",
            ".5",
            "-3",
            "3.001",
            "3,00",
            "1e3",
            " 3",
            "99999999999999999999",
        ] {
            assert_eq!(read(wrong, "USD"), None, "{wrong}");
        }
        for code in Money::currencies() {
            let money = Money::new(1234, code).unwrap();
            assert_eq!(Money::parse(&money.amount(), code), Some(money));
        }
    }
}
