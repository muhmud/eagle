//! Writes numbers by a d3-format pattern, the one Vega reads for an axis or a tooltip,
//! so that a number reads the same in a grid or a stat as on a chart. eagle reads this
//! part of the pattern:
//!
//!   [+][$][,][.precision][~][type]
//!
//!   +          a plus before a number above zero
//!   $          a dollar before the number
//!   ,          thousands grouped: 1,234
//!   precision  places after the point, or significant digits for `s`
//!   ~          trailing zeros dropped
//!   type       `f` fixed point, `d` whole, `%` times 100 with a percent sign, `s` with
//!              an SI prefix, as 12.3k; none writes the number as it is
//!
//! e.g. "$,.0f" writes 1234.5 as "$1,235", and "+.1%" writes 0.316 as "+31.6%".

use anyhow::{bail, Result};

#[derive(Clone, Debug)]
pub struct Format {
    /// The pattern as written, which a chart gives Vega.
    pub pattern: String,
    plus: bool,
    dollar: bool,
    group: bool,
    precision: Option<usize>,
    trim: bool,
    kind: Type,
}

#[derive(Clone, Copy, Debug)]
enum Type {
    Plain,
    Fixed,
    Whole,
    Percent,
    Si,
}

/// The prefixes of `s`, from 10^-24 to 10^24.
const PREFIXES: [&str; 17] = [
    "y", "z", "a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T", "P", "E", "Z", "Y",
];

impl Format {
    pub fn parse(pattern: &str) -> Result<Format> {
        let mut rest = pattern;
        let mut take = |prefix: char| match rest.strip_prefix(prefix) {
            Some(after) => {
                rest = after;
                true
            }
            None => false,
        };
        let plus = take('+');
        let dollar = take('$');
        let group = take(',');
        let pointed = take('.');
        let precision = if pointed {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let Ok(precision) = rest[..digits].parse::<usize>() else {
                bail!("the format {pattern:?} has no precision after its point");
            };
            rest = &rest[digits..];
            Some(precision.min(20))
        } else {
            None
        };
        let trim = match rest.strip_prefix('~') {
            Some(after) => {
                rest = after;
                true
            }
            None => false,
        };
        let kind = match rest {
            "" => Type::Plain,
            "f" => Type::Fixed,
            "d" => Type::Whole,
            "%" => Type::Percent,
            "s" => Type::Si,
            _ => bail!("eagle cannot read the format {pattern:?}, of which it reads [+][$][,][.precision][~] then f, d, % or s"),
        };
        Ok(Format {
            pattern: pattern.to_string(),
            plus,
            dollar,
            group,
            precision,
            trim,
            kind,
        })
    }

    pub fn write(&self, number: f64) -> String {
        if !number.is_finite() {
            return number.to_string();
        }
        let size = number.abs();
        let (mut digits, suffix) = match self.kind {
            Type::Plain => (size.to_string(), ""),
            Type::Fixed => (fixed(size, self.precision.unwrap_or(6)), ""),
            Type::Whole => (fixed(size, 0), ""),
            Type::Percent => (fixed(size * 100.0, self.precision.unwrap_or(6)), "%"),
            Type::Si => si(size, self.precision.unwrap_or(6).max(1)),
        };
        if self.trim && digits.contains('.') {
            digits = digits.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        if self.group {
            digits = grouped(&digits);
        }
        let zero = digits.chars().all(|c| matches!(c, '0' | '.' | ','));
        let sign = match (number < 0.0, zero) {
            (_, true) => "",
            (true, false) => "−",
            (false, false) if self.plus => "+",
            _ => "",
        };
        let dollar = if self.dollar { "$" } else { "" };
        format!("{sign}{dollar}{digits}{suffix}")
    }
}

/// `size`, at least 0, to `digits` significant digits with the prefix of its thousands.
/// It is rounded before its prefix is chosen, so 999,600 to 3 digits is 1.00M.
fn si(size: f64, digits: usize) -> (String, &'static str) {
    if size == 0.0 {
        return (fixed(0.0, digits - 1), "");
    }
    let step = 10f64.powi(size.log10().floor() as i32 + 1 - digits as i32);
    let rounded = (size / step).round() * step;
    let place = ((rounded.log10() / 3.0).floor() as i32).clamp(-8, 8);
    let scaled = rounded / 1000f64.powi(place);
    let whole = scaled.log10().floor() as i32 + 1;
    let places = (digits as i32 - whole).max(0) as usize;
    (fixed(scaled, places), PREFIXES[(place + 8) as usize])
}

/// `size`, at least 0, to `places` after the point, with a half rounded up as Vega
/// rounds it, where `format!()` would round it to even.
fn fixed(size: f64, places: usize) -> String {
    let scale = 10f64.powi(places as i32);
    let rounded = (size * scale).round() / scale;
    format!("{rounded:.places$}")
}

/// `digits` with commas between the thousands of its whole part.
fn grouped(digits: &str) -> String {
    let (whole, fraction) = match digits.find('.') {
        Some(point) => digits.split_at(point),
        None => (digits, ""),
    };
    let mut out = String::new();
    for (place, c) in whole.chars().enumerate() {
        if place > 0 && (whole.len() - place) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out + fraction
}

#[cfg(test)]
mod tests {
    use super::Format;

    fn write(pattern: &str, number: f64) -> String {
        Format::parse(pattern).unwrap().write(number)
    }

    #[test]
    fn writes_money_grouped() {
        assert_eq!(write("$,.0f", 1234.5), "$1,235");
        assert_eq!(write("$,.2f", -1234567.891), "−$1,234,567.89");
    }

    #[test]
    fn writes_a_percent_with_its_sign() {
        assert_eq!(write("+.1%", 0.3164), "+31.6%");
        assert_eq!(write("+.1%", -0.05), "−5.0%");
        assert_eq!(write("+.1%", 0.0), "0.0%");
    }

    #[test]
    fn writes_si_prefixes() {
        assert_eq!(write(".3s", 1234.0), "1.23k");
        assert_eq!(write(".3s", 999_600.0), "1.00M");
        assert_eq!(write("$.2~s", 523_268.94), "$520k");
    }

    #[test]
    fn trims_zeros() {
        assert_eq!(write(",.2~f", 1200.5), "1,200.5");
        assert_eq!(write(",.2~f", 1200.0), "1,200");
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        assert!(Format::parse("$,.2e").is_err());
        assert!(Format::parse(".f").is_err());
    }
}
