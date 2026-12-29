//! Enforcement levels and their strictness order ([rules.md §4](../../docs/rules.md)).

use std::cmp::Ordering;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum FrictionKind {
    /// Wait before continuing.
    Delay {
        #[serde(with = "crate::serde_ms", rename = "ms")]
        delay: Duration,
    },
    /// Type a sentence before continuing: `text`, or [`DEFAULT_PHRASE`].
    TypePhrase {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// Scan a QR code or barcode that is somewhere else
    /// ([ADR 0048](../../docs/adr/0048-harder-pauses.md)).
    Scan {
        /// A salted hash of what the code says.
        code: String,
        /// Where or what it is, in the user's words.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
    },
    /// Confirm a dialog.
    Confirm,
}

pub const DEFAULT_PHRASE: &str = "I want to spend my time on this now.";
/// The longest sentence, label and code of a pause.
const MAX_PHRASE: usize = 300;
const MAX_LABEL: usize = 60;
const MAX_CODE: usize = 200;

impl FrictionKind {
    pub fn phrase(&self) -> Option<&str> {
        match self {
            FrictionKind::TypePhrase { text } => Some(text.as_deref().unwrap_or(DEFAULT_PHRASE)),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let chars = |s: &str| s.chars().count();
        match self {
            FrictionKind::TypePhrase { text: Some(t) } if as_typed(t).is_empty() => {
                Err("the sentence to type is empty".into())
            }
            FrictionKind::TypePhrase { text: Some(t) } if chars(t) > MAX_PHRASE => Err(format!(
                "the sentence to type is longer than {MAX_PHRASE} characters"
            )),
            FrictionKind::Scan { code, .. } if code.is_empty() || code.len() > MAX_CODE => {
                Err("no code to scan was chosen".into())
            }
            FrictionKind::Scan { label, .. } if chars(label) > MAX_LABEL => Err(format!(
                "the name of the code is longer than {MAX_LABEL} characters"
            )),
            _ => Ok(()),
        }
    }
}

/// What matters of a typed sentence: not capitals, spaces or which kind of
/// quotes and dashes a keyboard makes, nor the full stop.
fn as_typed(s: &str) -> String {
    let plain: String = s
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{02bc}' => '\'',
            '\u{201c}' | '\u{201d}' | '\u{00ab}' | '\u{00bb}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            c => c,
        })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    words.join(" ").trim_end_matches('.').to_lowercase()
}

pub fn phrase_typed(phrase: &str, typed: &str) -> bool {
    as_typed(phrase) == as_typed(typed)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Allow,
    Warn,
    Friction(FrictionKind),
    Block,
}

impl Level {
    /// Strictness rank: `Block > Friction > Warn > Allow`.
    pub fn rank(&self) -> u8 {
        match self {
            Level::Allow => 0,
            Level::Warn => 1,
            Level::Friction(_) => 2,
            Level::Block => 3,
        }
    }

    /// Total order on strictness. Within `Friction`, a longer delay or
    /// sentence is stricter; scan > delay > phrase > confirm. Total so that
    /// "most restrictive wins" never depends on evaluation order.
    pub fn cmp_strictness(&self, other: &Level) -> Ordering {
        self.rank()
            .cmp(&other.rank())
            .then_with(|| match (self, other) {
                (Level::Friction(a), Level::Friction(b)) => friction_key(a).cmp(&friction_key(b)),
                _ => Ordering::Equal,
            })
    }

    pub fn is_stricter_than(&self, other: &Level) -> bool {
        self.cmp_strictness(other) == Ordering::Greater
    }

    /// Whether changing `old` into this keeps at least its strictness. A
    /// sentence may become another one as long; another code may be nearer.
    pub fn at_least(&self, old: &Level) -> bool {
        match (self, old) {
            (
                Level::Friction(FrictionKind::Scan { code: a, .. }),
                Level::Friction(FrictionKind::Scan { code: b, .. }),
            ) => a == b,
            (Level::Friction(a), Level::Friction(b)) => {
                let ((k, n, _), (l, m, _)) = (friction_key(a), friction_key(b));
                (k, n) >= (l, m)
            }
            _ => self.rank() >= old.rank(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Level::Friction(f) => f.validate(),
            _ => Ok(()),
        }
    }
}

/// The kind, how much of it, and something to tell equals apart.
fn friction_key(f: &FrictionKind) -> (u8, u128, &str) {
    match f {
        FrictionKind::Confirm => (0, 0, ""),
        FrictionKind::TypePhrase { .. } => {
            let phrase = f.phrase().unwrap_or_default();
            (1, as_typed(phrase).chars().count() as u128, phrase)
        }
        FrictionKind::Delay { delay } => (2, delay.as_millis(), ""),
        FrictionKind::Scan { code, .. } => (3, 0, code),
    }
}

/// The strictest of several levels; `Allow` when empty.
pub fn strictest<'a>(levels: impl IntoIterator<Item = &'a Level>) -> Level {
    levels
        .into_iter()
        .max_by(|a, b| a.cmp_strictness(b))
        .cloned()
        .unwrap_or(Level::Allow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order() {
        let d = |s| {
            Level::Friction(FrictionKind::Delay {
                delay: Duration::from_secs(s),
            })
        };
        assert!(Level::Block.is_stricter_than(&d(600)));
        let phrase = |t: Option<&str>| {
            Level::Friction(FrictionKind::TypePhrase {
                text: t.map(str::to_owned),
            })
        };
        assert!(d(60).is_stricter_than(&phrase(None)));
        assert!(phrase(None).is_stricter_than(&phrase(Some("yes"))));
        assert!(phrase(None).is_stricter_than(&Level::Friction(FrictionKind::Confirm)));
        let scan = |c: &str| {
            Level::Friction(FrictionKind::Scan {
                code: c.into(),
                label: String::new(),
            })
        };
        assert!(scan("a").is_stricter_than(&d(600)));
        assert!(Level::Block.is_stricter_than(&scan("a")));
        // Of two codes one wins, always the same one.
        assert!(scan("b").is_stricter_than(&scan("a")));

        assert!(phrase(Some("abc")).at_least(&phrase(Some("xyz"))));
        assert!(!phrase(Some("ab")).at_least(&phrase(Some("xyz"))));
        assert!(!scan("b").at_least(&scan("a")) && !scan("a").at_least(&scan("b")));
        assert!(scan("a").at_least(&scan("a")) && scan("a").at_least(&d(60)));
        assert!(!d(60).at_least(&Level::Block) && d(60).at_least(&Level::Warn));
        assert!(d(120).is_stricter_than(&d(60)));
        assert!(Level::Warn.is_stricter_than(&Level::Allow));
        assert_eq!(strictest(&[]), Level::Allow);
        assert_eq!(strictest(&[Level::Warn, Level::Block, d(5)]), Level::Block);
    }

    #[test]
    fn a_sentence_as_keyboards_write_it() {
        let p = "I don't need this - really.";
        for ok in [
            p,
            "i don\u{2019}t  need this \u{2014} really",
            " I DON'T NEED THIS - REALLY. ",
        ] {
            assert!(phrase_typed(p, ok), "{ok}");
        }
        for no in ["", "I need this - really.", "I don't need this"] {
            assert!(!phrase_typed(p, no), "{no}");
        }
    }

    #[test]
    fn pauses_as_rules_write_them() {
        let read = |t: &str| serde_json::from_str::<Level>(t).unwrap();
        let old = read(r#"{"friction":{"kind":"type_phrase"}}"#);
        let Level::Friction(f) = &old else { panic!() };
        assert_eq!(f.phrase(), Some(DEFAULT_PHRASE));
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            r#"{"friction":{"kind":"type_phrase"}}"#
        );
        old.validate().unwrap();
        for bad in [
            r#"{"friction":{"kind":"type_phrase","text":" . "}}"#,
            r#"{"friction":{"kind":"scan","code":""}}"#,
        ] {
            assert!(read(bad).validate().is_err(), "{bad}");
        }
        read(r#"{"friction":{"kind":"scan","code":"x","label":"Shampoo"}}"#)
            .validate()
            .unwrap();
    }
}
