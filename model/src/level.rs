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
    /// Type a phrase before continuing.
    TypePhrase,
    /// Confirm a dialog.
    Confirm,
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

    /// Total order on strictness. Within `Friction`, a longer delay is
    /// stricter; delay > phrase > confirm. Total so that "most restrictive
    /// wins" never depends on evaluation order.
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
}

fn friction_key(f: &FrictionKind) -> (u8, Duration) {
    match f {
        FrictionKind::Confirm => (0, Duration::ZERO),
        FrictionKind::TypePhrase => (1, Duration::ZERO),
        FrictionKind::Delay { delay } => (2, *delay),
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
        assert!(d(60).is_stricter_than(&Level::Friction(FrictionKind::TypePhrase)));
        assert!(d(120).is_stricter_than(&d(60)));
        assert!(Level::Warn.is_stricter_than(&Level::Allow));
        assert_eq!(strictest(&[]), Level::Allow);
        assert_eq!(strictest(&[Level::Warn, Level::Block, d(5)]), Level::Block);
    }
}
