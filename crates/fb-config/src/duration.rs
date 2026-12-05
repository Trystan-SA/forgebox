//! Go-compatible duration parsing and formatting (`time.ParseDuration`,
//! `Duration.String`), and a serde adapter for YAML string durations.

use std::time::Duration;

use serde::{Deserialize, Deserializer, Serializer};

/// Error returned by [`parse`], with the same messages as Go's `time.ParseDuration`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    /// The input was not a valid duration.
    #[error("time: invalid duration {0:?}")]
    Invalid(String),
    /// A number was missing its unit.
    #[error("time: missing unit in duration {0:?}")]
    MissingUnit(String),
    /// The unit is not one of `ns`, `us`, `µs`, `μs`, `ms`, `s`, `m`, `h`.
    #[error("time: unknown unit {unit:?} in duration {input:?}")]
    UnknownUnit {
        /// The unit text found.
        unit: String,
        /// The full input.
        input: String,
    },
    /// The duration does not fit in 63 bits of nanoseconds.
    #[error("time: invalid duration {0:?}")]
    Overflow(String),
    /// The duration is negative and cannot be a [`std::time::Duration`].
    #[error("negative duration {0:?} is not supported")]
    Negative(String),
}

const LIMIT: u64 = 1 << 63;

fn unit_nanos(unit: &str) -> Option<u64> {
    Some(match unit {
        "ns" => 1,
        "us" | "\u{b5}s" | "\u{3bc}s" => 1_000,
        "ms" => 1_000_000,
        "s" => 1_000_000_000,
        "m" => 60 * 1_000_000_000,
        "h" => 3600 * 1_000_000_000,
        _ => return None,
    })
}

fn leading_int(s: &str) -> Option<(u64, &str)> {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    let mut v: u64 = 0;
    for b in s[..end].bytes() {
        if v > LIMIT / 10 {
            return None;
        }
        v = v * 10 + u64::from(b - b'0');
        if v > LIMIT {
            return None;
        }
    }
    Some((v, &s[end..]))
}

fn leading_fraction(s: &str) -> (u64, f64, &str) {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    let mut v: u64 = 0;
    let mut scale = 1.0_f64;
    let mut overflow = false;
    for b in s[..end].bytes() {
        if overflow {
            continue;
        }
        if v > (LIMIT - 1) / 10 {
            overflow = true;
            continue;
        }
        let y = v * 10 + u64::from(b - b'0');
        if y > LIMIT {
            overflow = true;
            continue;
        }
        v = y;
        scale *= 10.0;
    }
    (v, scale, &s[end..])
}

/// Parses a duration string exactly as Go's `time.ParseDuration` does.
///
/// Negative non-zero results are rejected with [`ParseError::Negative`]
/// because [`std::time::Duration`] is unsigned.
pub fn parse(input: &str) -> Result<Duration, ParseError> {
    let invalid = || ParseError::Invalid(input.to_string());
    let mut s = input;
    let mut neg = false;
    if let Some(rest) = s.strip_prefix('-') {
        neg = true;
        s = rest;
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest;
    }
    if s == "0" {
        return Ok(Duration::ZERO);
    }
    if s.is_empty() {
        return Err(invalid());
    }
    let mut total: u64 = 0;
    while !s.is_empty() {
        let first = s.as_bytes()[0];
        if first != b'.' && !first.is_ascii_digit() {
            return Err(invalid());
        }
        let before = s.len();
        let (mut v, rest) =
            leading_int(s).ok_or_else(|| ParseError::Overflow(input.to_string()))?;
        s = rest;
        let pre = before != s.len();
        let mut f = 0_u64;
        let mut scale = 1.0_f64;
        let mut post = false;
        if let Some(rest) = s.strip_prefix('.') {
            let before = rest.len();
            let (ff, sc, rest) = leading_fraction(rest);
            f = ff;
            scale = sc;
            s = rest;
            post = before != s.len();
        }
        if !pre && !post {
            return Err(invalid());
        }
        let unit_len = s
            .char_indices()
            .find(|(_, c)| *c == '.' || c.is_ascii_digit())
            .map_or(s.len(), |(i, _)| i);
        if unit_len == 0 {
            return Err(ParseError::MissingUnit(input.to_string()));
        }
        let unit = &s[..unit_len];
        s = &s[unit_len..];
        let unit_ns = unit_nanos(unit).ok_or_else(|| ParseError::UnknownUnit {
            unit: unit.to_string(),
            input: input.to_string(),
        })?;
        if v > LIMIT / unit_ns {
            return Err(ParseError::Overflow(input.to_string()));
        }
        v *= unit_ns;
        if f > 0 {
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            #[allow(clippy::cast_sign_loss)]
            let add = (f as f64 * (unit_ns as f64 / scale)) as u64;
            v += add;
            if v > LIMIT {
                return Err(ParseError::Overflow(input.to_string()));
            }
        }
        total += v;
        if total > LIMIT {
            return Err(ParseError::Overflow(input.to_string()));
        }
    }
    if neg {
        if total == 0 {
            return Ok(Duration::ZERO);
        }
        return Err(ParseError::Negative(input.to_string()));
    }
    if total > LIMIT - 1 {
        return Err(ParseError::Overflow(input.to_string()));
    }
    Ok(Duration::from_nanos(total))
}

fn frac_string(value: u64, digits: usize) -> String {
    let s = format!("{value:0digits$}");
    let t = s.trim_end_matches('0');
    if t.is_empty() {
        String::new()
    } else {
        format!(".{t}")
    }
}

/// Formats a duration exactly as Go's `time.Duration.String` does.
#[must_use]
pub fn format(d: Duration) -> String {
    let ns = d.as_nanos().min(u128::from(u64::MAX >> 1));
    let ns = u64::try_from(ns).unwrap_or(u64::MAX >> 1);
    if ns == 0 {
        return "0s".to_string();
    }
    if ns < 1_000 {
        return format!("{ns}ns");
    }
    if ns < 1_000_000 {
        return format!("{}{}\u{b5}s", ns / 1_000, frac_string(ns % 1_000, 3));
    }
    if ns < 1_000_000_000 {
        return format!("{}{}ms", ns / 1_000_000, frac_string(ns % 1_000_000, 6));
    }
    let frac = ns % 1_000_000_000;
    let secs = ns / 1_000_000_000;
    let (s, m, h) = (secs % 60, (secs / 60) % 60, secs / 3600);
    let mut out = String::new();
    if h > 0 {
        out.push_str(&format!("{h}h"));
    }
    if h > 0 || m > 0 {
        out.push_str(&format!("{m}m"));
    }
    out.push_str(&format!("{s}{}s", frac_string(frac, 9)));
    out
}

/// serde adapter (`#[serde(with = "fb_config::duration::serde_go")]`): YAML
/// strings in, Go-formatted strings out. Integers are rejected, as in Go.
pub mod serde_go {
    use super::{Deserialize, Deserializer, Duration, Serializer, format, parse};

    /// Serializes as a Go duration string.
    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format(*d))
    }

    /// Deserializes from a Go duration string.
    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<Duration, D::Error> {
        let text = String::deserialize(de)?;
        parse(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cases() {
        let cases: [(&str, Option<Duration>); 16] = [
            ("0", Some(Duration::ZERO)),
            ("30s", Some(Duration::from_secs(30))),
            ("5m", Some(Duration::from_secs(300))),
            ("1h30m", Some(Duration::from_secs(5400))),
            ("1.5s", Some(Duration::from_millis(1500))),
            (".5s", Some(Duration::from_millis(500))),
            ("100ms", Some(Duration::from_millis(100))),
            ("10us", Some(Duration::from_micros(10))),
            ("10\u{b5}s", Some(Duration::from_micros(10))),
            ("+5s", Some(Duration::from_secs(5))),
            ("-0s", Some(Duration::ZERO)),
            ("", None),
            ("5", None),
            ("5x", None),
            ("-5s", None),
            ("s", None),
        ];
        for (input, want) in cases {
            assert_eq!(parse(input).ok(), want, "input {input:?}");
        }
    }

    #[test]
    fn parse_overflow() {
        assert!(matches!(
            parse("9223372036854775808ns"),
            Err(ParseError::Overflow(_))
        ));
        assert!(matches!(parse("9999999999h"), Err(ParseError::Overflow(_))));
    }

    #[test]
    fn format_cases() {
        let cases = [
            (Duration::ZERO, "0s"),
            (Duration::from_secs(300), "5m0s"),
            (Duration::from_secs(30), "30s"),
            (Duration::from_secs(3600), "1h0m0s"),
            (Duration::from_millis(1500), "1.5s"),
            (Duration::from_millis(100), "100ms"),
            (Duration::from_micros(10), "10\u{b5}s"),
            (Duration::from_nanos(7), "7ns"),
            (
                Duration::from_secs(72 * 3600 + 180) + Duration::from_millis(500),
                "72h3m0.5s",
            ),
        ];
        for (d, want) in cases {
            assert_eq!(format(d), want);
            assert_eq!(parse(want).ok(), Some(d));
        }
    }
}
