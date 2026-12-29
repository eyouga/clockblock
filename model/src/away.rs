//! When nobody was there ([ADR 0055](../../docs/adr/0055-away-log.md)).
//!
//! Devices record away stretches apart from what was in front. What of them
//! counts as away is decided here, when reading, by devices and server alike.

use std::fmt;
use std::str::FromStr;

/// Without input for this long is recorded.
pub const RECORDED_AFTER_MS: i64 = 60_000;
/// Without input for this long is away, unless a device is set otherwise.
pub const AWAY_AFTER_MS: i64 = 180_000;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AwayReason {
    /// The device was on, and nobody touched it.
    NoInput,
    Locked,
    ScreenOff,
}

impl AwayReason {
    pub fn as_str(self) -> &'static str {
        match self {
            AwayReason::NoInput => "no_input",
            AwayReason::Locked => "locked",
            AwayReason::ScreenOff => "screen_off",
        }
    }

    /// Nobody can see what is behind it: away from the first second.
    pub fn hides(self) -> bool {
        self != AwayReason::NoInput
    }
}

impl fmt::Display for AwayReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AwayReason {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        [Self::NoInput, Self::Locked, Self::ScreenOff]
            .into_iter()
            .find(|r| r.as_str() == s)
            .ok_or_else(|| format!("`{s}` is not a reason for being away"))
    }
}

/// An away stretch: its reason, start and end.
pub type Away = (AwayReason, i64, i64);

/// Those of one device's away stretches that count, by start.
///
/// Stretches that touch are one absence: an input in between leaves a gap.
/// It counts from `after_ms` without input on, or if any of it was locked or
/// with the screen off. A screen that went off by itself was left before,
/// while whoever locks it touched something first.
pub fn absences(mut away: Vec<Away>, after_ms: i64) -> Vec<Away> {
    away.sort_unstable_by_key(|(_, start, end)| (*start, *end));
    away.chunk_by(|a, b| b.1 <= a.2)
        .filter(|one| {
            let idle: i64 = one.iter().map(|(_, start, end)| end - start).sum();
            idle >= after_ms || one.iter().any(|(reason, ..)| reason.hides())
        })
        .flatten()
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::AwayReason::*;
    use super::*;

    const MIN: i64 = 60_000;

    fn counted(away: &[(AwayReason, i64, i64)]) -> Vec<(AwayReason, i64, i64)> {
        let ms = away.iter().map(|(r, s, e)| (*r, s * MIN, e * MIN));
        let mut out = absences(ms.collect(), AWAY_AFTER_MS);
        for (_, s, e) in &mut out {
            *s /= MIN;
            *e /= MIN;
        }
        out
    }

    #[test]
    fn a_short_time_without_input_is_not_away() {
        assert_eq!(counted(&[(NoInput, 0, 2)]), []);
        assert_eq!(counted(&[(NoInput, 0, 3)]), [(NoInput, 0, 3)]);
        assert_eq!(
            counted(&[(NoInput, 0, 2), (NoInput, 10, 12), (NoInput, 20, 40)]),
            [(NoInput, 20, 40)]
        );
        // Another choice, for the past too.
        assert_eq!(absences(vec![(NoInput, 0, 2 * MIN)], MIN).len(), 1);
        assert_eq!(absences(vec![(NoInput, 0, 9 * MIN)], 10 * MIN), []);
    }

    #[test]
    fn locked_and_screen_off_always_are() {
        assert_eq!(
            counted(&[(Locked, 0, 1), (ScreenOff, 5, 6)]),
            [(Locked, 0, 1), (ScreenOff, 5, 6)]
        );
        // The screen went off by itself: nobody had been there.
        let off = [(NoInput, 0, 2), (ScreenOff, 2, 9)];
        assert_eq!(counted(&off), off);
        // Someone locked it.
        let locked = vec![(NoInput, 0, 2 * MIN), (Locked, 2 * MIN + 1, 9 * MIN)];
        assert_eq!(absences(locked.clone(), AWAY_AFTER_MS), locked[1..]);
    }

    #[test]
    fn one_absence_can_be_several_stretches() {
        // Cut for being so long, or by a deletion that began in between.
        for rest in [721, 725] {
            let long = [(NoInput, 0, 720), (NoInput, 720, rest)];
            assert_eq!(counted(&long), long);
        }
        let cut = [(NoInput, 0, 2), (NoInput, 2, 4)];
        assert_eq!(counted(&[cut[1], cut[0]]), cut);
        // One touch ends the first.
        let touched = vec![(NoInput, 0, 2 * MIN), (NoInput, 2 * MIN + 1, 4 * MIN)];
        assert_eq!(absences(touched, AWAY_AFTER_MS), []);
    }

    #[test]
    fn reasons_read_as_they_are_written() {
        for r in [NoInput, Locked, ScreenOff] {
            assert_eq!(r.as_str().parse(), Ok(r));
            assert_eq!(serde_json::to_value(r).unwrap(), r.as_str());
        }
        assert!("bored".parse::<AwayReason>().is_err());
    }
}
