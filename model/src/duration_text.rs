//! Human-friendly durations for bundles and the CLI: `60m`, `1h30m`, `45s`,
//! or a plain number of seconds.

use std::fmt::Write as _;
use std::time::Duration;

/// Parses `1h30m`, `60m`, `45s`, `2h`, or a bare number of seconds.
pub fn parse(text: &str) -> Result<Duration, String> {
    let s = text.trim();
    if s.is_empty() {
        return Err("empty duration".into());
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Ok(Duration::from_secs(secs));
    }
    let mut total: u64 = 0;
    let mut number = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let unit = match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return Err(format!("unknown unit {c:?} in {s:?} (use h, m or s)")),
        };
        if number.is_empty() {
            return Err(format!("missing number before {c:?} in {s:?}"));
        }
        let n: u64 = number
            .parse()
            .map_err(|_| format!("number too large in {s:?}"))?;
        total = n
            .checked_mul(unit)
            .and_then(|v| total.checked_add(v))
            .ok_or_else(|| format!("duration too large: {s:?}"))?;
        number.clear();
    }
    if !number.is_empty() {
        return Err(format!("missing unit after {number:?} in {s:?}"));
    }
    Ok(Duration::from_secs(total))
}

/// Compact form, whole seconds: `1h30m`, `45s`, `0s`.
pub fn format(d: Duration) -> String {
    let s = d.as_secs();
    let (h, m, sec) = (s / 3600, s % 3600 / 60, s % 60);
    let mut out = String::new();
    if h > 0 {
        let _ = write!(out, "{h}h");
    }
    if m > 0 {
        let _ = write!(out, "{m}m");
    }
    if sec > 0 || out.is_empty() {
        let _ = write!(out, "{sec}s");
    }
    out
}

/// [`as_text`] for one that may be left out.
pub mod as_text_if_any {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    #[derive(Deserialize)]
    struct Text(#[serde(with = "super::as_text")] Duration);

    pub fn serialize<S: Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(d) => super::as_text::serialize(d, s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Duration>, D::Error> {
        Ok(Option::<Text>::deserialize(d)?.map(|t| t.0))
    }
}

/// `#[serde(with = "crate::duration_text::as_text")]`: written as text,
/// read from text or from a number of seconds.
pub mod as_text {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::format(*d))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Secs(u64),
            Text(String),
        }
        match Raw::deserialize(d)? {
            Raw::Secs(n) => Ok(Duration::from_secs(n)),
            Raw::Text(t) => super::parse(&t).map_err(serde::de::Error::custom),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_forms() {
        assert_eq!(parse("60m"), Ok(Duration::from_secs(3600)));
        assert_eq!(parse("1h30m"), Ok(Duration::from_secs(5400)));
        assert_eq!(parse(" 45s "), Ok(Duration::from_secs(45)));
        assert_eq!(parse("90"), Ok(Duration::from_secs(90)));
        assert_eq!(parse("2h5s"), Ok(Duration::from_secs(7205)));
    }

    #[test]
    fn rejects_bad_input() {
        for bad in ["", "m", "5x", "10", "h1", "1h30"] {
            if bad == "10" {
                continue; // plain seconds are valid
            }
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert!(parse("99999999999999999999h").is_err());
    }

    #[test]
    fn formats_and_round_trips() {
        for (d, s) in [(0, "0s"), (45, "45s"), (3600, "1h"), (5405, "1h30m5s")] {
            assert_eq!(format(Duration::from_secs(d)), s);
            assert_eq!(parse(s), Ok(Duration::from_secs(d)));
        }
    }
}
