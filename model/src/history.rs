//! How long history is kept
//! ([ADR 0043](../../docs/adr/0043-history.md)): `off`, a length or for ever.

use std::fmt;
use std::str::FromStr;

const YEAR: u32 = 365;
/// A century: beyond it, `forever` is what is meant.
const MAX_DAYS: u32 = 100 * YEAR;

/// Written `off`, `90d`, `2y` or `forever`. Ordered from least to most, so
/// the shorter of two limits is their minimum.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(into = "String", try_from = "String")]
pub enum Keep {
    Off,
    Days(u32),
    Forever,
}

impl Keep {
    /// What is older than this goes; `None` when nothing does.
    pub fn cutoff_ms(self, now_ms: i64) -> Option<i64> {
        match self {
            Keep::Off => Some(now_ms),
            Keep::Days(d) => Some(now_ms.saturating_sub(i64::from(d) * 86_400_000)),
            Keep::Forever => None,
        }
    }
}

impl fmt::Display for Keep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Keep::Off => f.write_str("off"),
            Keep::Days(d) if d % YEAR == 0 => write!(f, "{}y", d / YEAR),
            Keep::Days(d) => write!(f, "{d}d"),
            Keep::Forever => f.write_str("forever"),
        }
    }
}

impl FromStr for Keep {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("`{s}` is not off, a length like 90d or 2y, or forever");
        let t = s.trim().to_ascii_lowercase();
        let (number, unit) = match t.as_str() {
            "off" => return Ok(Keep::Off),
            "forever" => return Ok(Keep::Forever),
            _ => {
                if let Some(n) = t.strip_suffix('d') {
                    (n, 1)
                } else if let Some(n) = t.strip_suffix('y') {
                    (n, YEAR)
                } else {
                    return Err(bad());
                }
            }
        };
        let days = number
            .parse::<u32>()
            .ok()
            .and_then(|n| n.checked_mul(unit))
            .ok_or_else(bad)?;
        match days {
            0 => Err(format!("`{s}` keeps nothing: use off")),
            d if d > MAX_DAYS => Err(format!("`{s}` is over a century: use forever")),
            d => Ok(Keep::Days(d)),
        }
    }
}

impl From<Keep> for String {
    fn from(k: Keep) -> String {
        k.to_string()
    }
}

impl TryFrom<String> for Keep {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes() {
        for (text, keep) in [
            ("off", Keep::Off),
            ("14d", Keep::Days(14)),
            ("1y", Keep::Days(365)),
            ("forever", Keep::Forever),
        ] {
            assert_eq!(text.parse(), Ok(keep));
            assert_eq!(keep.to_string(), text);
        }
        assert_eq!(" 730D ".parse(), Ok(Keep::Days(730)));
        assert_eq!(Keep::Days(730).to_string(), "2y");
        for bad in [
            "",
            "d",
            "0d",
            "-3d",
            "3",
            "3w",
            "101y",
            "99999999999d",
            "4000000000y",
        ] {
            assert!(bad.parse::<Keep>().is_err(), "{bad}");
        }
        assert_eq!(serde_json::to_string(&Keep::Days(90)).unwrap(), "\"90d\"");
        assert_eq!(
            serde_json::from_str::<Keep>("\"2y\"").unwrap(),
            Keep::Days(730)
        );
        assert!(serde_json::from_str::<Keep>("\"soon\"").is_err());
    }

    #[test]
    fn the_shorter_limit_is_the_minimum() {
        assert!(Keep::Off < Keep::Days(1));
        assert!(Keep::Days(90) < Keep::Days(365));
        assert_eq!(Keep::Forever.min(Keep::Days(365)), Keep::Days(365));
        assert_eq!(Keep::Forever.cutoff_ms(5), None);
        assert_eq!(Keep::Off.cutoff_ms(5), Some(5));
        assert_eq!(Keep::Days(1).cutoff_ms(86_400_007), Some(7));
    }
}
