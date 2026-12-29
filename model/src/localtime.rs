//! Local calendar time for schedules and budget windows.
//!
//! The model has no time-zone database: the caller converts the wall clock
//! to a [`LocalDateTime`] (local day number + seconds into the day) with the
//! device's current offset ([budgets.md §1](../../docs/budgets.md) `timezone`).

use std::fmt;
use std::str::FromStr;

const DAY: u32 = 86_400;

/// Local date and time: days since 1970-01-01 (local) and seconds into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDateTime {
    pub day: i32,
    pub secs: u32,
}

impl LocalDateTime {
    pub fn new(day: i32, secs: u32) -> Self {
        assert!(secs < DAY, "secs out of range");
        Self { day, secs }
    }

    /// From Unix milliseconds and the local UTC offset in seconds.
    pub fn from_unix_millis(ms: i64, offset_secs: i32) -> Self {
        let local = ms.div_euclid(1000) + i64::from(offset_secs);
        Self {
            day: local.div_euclid(i64::from(DAY)) as i32,
            secs: local.rem_euclid(i64::from(DAY)) as u32,
        }
    }

    pub fn weekday(&self) -> Weekday {
        Weekday::of_day(self.day)
    }

    /// Seconds between two local instants (saturating at zero).
    pub fn secs_until(&self, later: &LocalDateTime) -> u64 {
        let a = i64::from(self.day) * i64::from(DAY) + i64::from(self.secs);
        let b = i64::from(later.day) * i64::from(DAY) + i64::from(later.secs);
        (b - a).max(0) as u64
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ];

    /// Monday = 0.
    pub fn index(self) -> u32 {
        self as u32
    }

    /// 1970-01-01 was a Thursday.
    pub fn of_day(day: i32) -> Weekday {
        Self::ALL[(day + 3).rem_euclid(7) as usize]
    }

    pub fn previous(self) -> Weekday {
        Self::ALL[((self.index() + 6) % 7) as usize]
    }
}

/// A time of day, `HH:MM` or `HH:MM:SS` in bundles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay(u32);

impl TimeOfDay {
    pub const MIDNIGHT: TimeOfDay = TimeOfDay(0);

    pub fn from_hm(h: u32, m: u32) -> Self {
        assert!(h < 24 && m < 60, "invalid time of day");
        TimeOfDay(h * 3600 + m * 60)
    }

    pub fn secs(self) -> u32 {
        self.0
    }
}

impl FromStr for TimeOfDay {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let parts: Vec<&str> = s.trim().split(':').collect();
        let bad = || format!("invalid time of day {s:?} (expected HH:MM)");
        if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.len() != 2) {
            return Err(bad());
        }
        let n: Vec<u32> = parts
            .iter()
            .map(|p| p.parse::<u32>().map_err(|_| bad()))
            .collect::<Result<_, _>>()?;
        let (h, m, sec) = (n[0], n[1], n.get(2).copied().unwrap_or(0));
        if h > 23 || m > 59 || sec > 59 {
            return Err(bad());
        }
        Ok(TimeOfDay(h * 3600 + m * 60 + sec))
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (h, m, s) = (self.0 / 3600, self.0 % 3600 / 60, self.0 % 60);
        if s == 0 {
            write!(f, "{h:02}:{m:02}")
        } else {
            write!(f, "{h:02}:{m:02}:{s:02}")
        }
    }
}

impl serde::Serialize for TimeOfDay {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for TimeOfDay {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// A weekly time range. `days` are the days the range **starts** on (empty =
/// every day). `end <= start` wraps past midnight (`22:00`–`07:00`);
/// `start == end` is the whole day.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeRange {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<Weekday>,
    pub start: TimeOfDay,
    pub end: TimeOfDay,
}

impl TimeRange {
    fn on(&self, d: Weekday) -> bool {
        self.days.is_empty() || self.days.contains(&d)
    }

    pub fn contains(&self, t: &LocalDateTime) -> bool {
        let (s, e, x) = (self.start.0, self.end.0, t.secs);
        let today = t.weekday();
        if s < e {
            self.on(today) && s <= x && x < e
        } else {
            // Wraps past midnight (or is the whole day when s == e).
            self.on(today) && x >= s || self.on(today.previous()) && x < e
        }
    }

    /// Minutes of the week (Monday 00:00 = 0) this range covers, for
    /// comparing schedules ([`covers`]).
    fn minutes(&self) -> impl Iterator<Item = u32> + '_ {
        let (s, e) = (self.start.0 / 60, self.end.0 / 60);
        let len = if e > s { e - s } else { 1440 - s + e };
        Weekday::ALL
            .into_iter()
            .filter(|d| self.on(*d))
            .flat_map(move |d| (0..len).map(move |i| (d.index() * 1440 + s + i) % 10_080))
    }
}

/// Whether any range in `ranges` contains `t`. An empty list never does.
pub fn any_contains(ranges: &[TimeRange], t: &LocalDateTime) -> bool {
    ranges.iter().any(|r| r.contains(t))
}

/// Seconds until `ranges` start or stop containing the time, by the local
/// clock. `None` if they always do or never do.
pub fn next_change(ranges: &[TimeRange], t: &LocalDateTime) -> Option<u64> {
    let now = any_contains(ranges, t);
    let edges: std::collections::BTreeSet<u32> =
        ranges.iter().flat_map(|r| [r.start.0, r.end.0]).collect();
    // A week later all is as now.
    (0..=7)
        .flat_map(|d| edges.iter().map(move |s| (d, *s)))
        .map(|(d, s)| LocalDateTime::new(t.day + d, s))
        .find(|at| at > t && any_contains(ranges, at) != now)
        .map(|at| t.secs_until(&at))
}

/// Whether `outer` covers every minute that `inner` covers. Ranges are
/// compared at minute resolution.
pub fn covers(outer: &[TimeRange], inner: &[TimeRange]) -> bool {
    let mut week = vec![false; 10_080];
    for m in outer.iter().flat_map(TimeRange::minutes) {
        week[m as usize] = true;
    }
    inner
        .iter()
        .flat_map(TimeRange::minutes)
        .all(|m| week[m as usize])
}

/// `YYYY-MM-DD` of a local day number (days since 1970-01-01).
pub fn iso_date(day: i32) -> String {
    // Howard Hinnant's civil_from_days.
    let z = day as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Start day of [`Window::Visit`]: it isn't tied to one.
pub const VISIT: i32 = i32::MIN;

/// Windows of an hour have numbers from here on: hours since 1970, above every
/// day there is. So one number names any window, and a budget that changes
/// from a day to an hour starts a new counter.
pub const FIRST_HOUR: i32 = 1_000_000;

/// The number of the window that starts on `day`, or at an hour of it.
pub fn window_start(day: i32, hour: Option<u8>) -> i32 {
    hour.map_or(day, |h| {
        day.saturating_mul(24)
            .saturating_add(FIRST_HOUR + i32::from(h))
    })
}

/// The local day a window starts on, and the hour if it is one of an hour.
pub fn window_parts(start: i32) -> (i32, Option<u8>) {
    if start < FIRST_HOUR {
        return (start, None);
    }
    let h = start - FIRST_HOUR;
    (h / 24, Some((h % 24) as u8))
}

/// Budget window kinds. Days and weeks start at `day_start`, weeks on Monday;
/// hours on the hour ([ADR 0051](../../docs/adr/0051-budgets-per-hour.md)).
/// A visit lasts while the budget's targets stay in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    Hour,
    Day,
    Week,
    Visit,
}

impl Window {
    /// The window containing `t`, by the local day it started on
    /// ([`window_parts`] for an hour).
    pub fn start(self, t: &LocalDateTime, day_start: TimeOfDay) -> i32 {
        let d = if t.secs >= day_start.0 {
            t.day
        } else {
            t.day - 1
        };
        match self {
            Window::Hour => window_start(t.day, Some((t.secs / 3600) as u8)),
            Window::Day => d,
            Window::Week => d - Weekday::of_day(d).index() as i32,
            Window::Visit => VISIT,
        }
    }

    /// The windows before the one that started on `start` in which earned time
    /// may have been left over, oldest first
    /// ([ADR 0053](../../docs/adr/0053-kept-time.md)): two weeks of days, with
    /// the one that is open, or the week before.
    pub fn earlier(self, start: i32) -> impl Iterator<Item = i32> {
        let (n, days) = match self {
            Window::Day => (13, 1),
            Window::Week => (1, 7),
            Window::Hour | Window::Visit => (0, 0),
        };
        (1..=n).rev().map(move |i| start.saturating_sub(i * days))
    }

    /// When the window containing `t` ends (the next reset). `t` for a visit,
    /// whose end isn't a matter of time.
    pub fn reset_at(self, t: &LocalDateTime, day_start: TimeOfDay) -> LocalDateTime {
        let days = match self {
            Window::Visit => return *t,
            Window::Hour => {
                let next = (t.secs / 3600 + 1) * 3600;
                return LocalDateTime::new(t.day + (next / 86_400) as i32, next % 86_400);
            }
            Window::Day => 1,
            Window::Week => 7,
        };
        LocalDateTime::new(self.start(t, day_start) + days, day_start.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates() {
        assert_eq!(iso_date(0), "1970-01-01");
        assert_eq!(iso_date(MON), "2026-12-14");
        assert_eq!(iso_date(11_016), "2000-02-29");
        assert_eq!(iso_date(-1), "1969-12-31");
    }

    fn at(day: i32, hm: &str) -> LocalDateTime {
        LocalDateTime::new(day, hm.parse::<TimeOfDay>().unwrap().secs())
    }

    fn range(days: &[Weekday], s: &str, e: &str) -> TimeRange {
        TimeRange {
            days: days.to_vec(),
            start: s.parse().unwrap(),
            end: e.parse().unwrap(),
        }
    }

    // 2026-12-14 is a Monday: day 20_801.
    const MON: i32 = 20_801;

    #[test]
    fn weekdays_and_conversion() {
        assert_eq!(Weekday::of_day(0), Weekday::Thu);
        assert_eq!(Weekday::of_day(MON), Weekday::Mon);
        assert_eq!(Weekday::of_day(-1), Weekday::Wed);
        assert_eq!(Weekday::Mon.previous(), Weekday::Sun);
        // 2026-12-14T09:30:00Z in Paris (UTC+1) is 10:30 local.
        let t = LocalDateTime::from_unix_millis(1_797_240_600_000, 3600);
        assert_eq!(t, at(MON, "10:30"));
    }

    #[test]
    fn times_of_day_parse_strictly() {
        assert_eq!("04:00".parse::<TimeOfDay>().unwrap().secs(), 14_400);
        assert_eq!("23:59:30".parse::<TimeOfDay>().unwrap().secs(), 86_370);
        for bad in ["4:00", "24:00", "12:60", "12", "ab:cd", "12:00:00:00"] {
            assert!(bad.parse::<TimeOfDay>().is_err(), "{bad}");
        }
        assert_eq!(TimeOfDay::from_hm(7, 5).to_string(), "07:05");
    }

    #[test]
    fn overnight_ranges_belong_to_their_start_day() {
        let bedtime = range(&[Weekday::Sun], "22:00", "07:00");
        assert!(bedtime.contains(&at(MON - 1, "23:00"))); // Sunday night
        assert!(bedtime.contains(&at(MON, "06:59"))); // Monday morning
        assert!(!bedtime.contains(&at(MON, "07:00")));
        assert!(!bedtime.contains(&at(MON, "23:00"))); // Monday night: not listed
        let work = range(&[], "09:00", "17:00");
        assert!(work.contains(&at(MON, "09:00")) && !work.contains(&at(MON, "17:00")));
        let all_day = range(&[Weekday::Mon], "00:00", "00:00");
        assert!(all_day.contains(&at(MON, "00:00")) && all_day.contains(&at(MON, "23:59")));
        assert!(!all_day.contains(&at(MON + 1, "00:00")));
    }

    #[test]
    fn coverage_is_minute_exact() {
        let evenings = [range(&[], "20:00", "23:00")];
        assert!(covers(
            &evenings,
            &[range(&[Weekday::Fri], "21:00", "22:00")]
        ));
        assert!(!covers(&evenings, &[range(&[], "19:59", "21:00")]));
        let nights = [range(&[], "22:00", "07:00")];
        assert!(covers(&nights, &[range(&[Weekday::Sat], "23:00", "06:00")]));
        assert!(covers(&[range(&[], "00:00", "00:00")], &nights));
        assert!(covers(&evenings, &[]));
    }

    #[test]
    fn ranges_tell_when_they_next_change() {
        let r = |days: &[Weekday], s: &str, e: &str| TimeRange {
            days: days.to_vec(),
            start: s.parse().unwrap(),
            end: e.parse().unwrap(),
        };
        let hours = |ranges: &[TimeRange], t: LocalDateTime| {
            next_change(ranges, &t).map(|s| s as f64 / 3600.0)
        };
        let work = [
            r(&[Weekday::Mon], "09:00", "12:00"),
            r(&[Weekday::Mon], "12:00", "17:00"),
        ];
        assert_eq!(hours(&work, at(MON, "08:30")), Some(0.5));
        assert_eq!(hours(&work, at(MON, "09:00")), Some(8.0), "no gap at noon");
        assert_eq!(hours(&work, at(MON, "17:00")), Some(6.0 * 24.0 + 16.0));
        let night = [r(&[], "22:00", "07:00")];
        assert_eq!(hours(&night, at(MON, "23:00")), Some(8.0));
        assert_eq!(hours(&[r(&[], "00:00", "00:00")], at(MON, "23:00")), None);
        assert_eq!(hours(&[], at(MON, "23:00")), None);
    }

    #[test]
    fn hours_are_windows_of_their_own() {
        let four: TimeOfDay = "04:00".parse().unwrap();
        // On the clock's hours, whatever the day starts at.
        let w = |t: &str| Window::Hour.start(&at(MON, t), four);
        assert_eq!(w("14:00"), w("14:59"));
        assert_eq!(w("15:00"), w("14:59") + 1);
        assert_eq!(window_parts(w("14:30")), (MON, Some(14)));
        assert_eq!(window_parts(w("03:30")), (MON, Some(3)));
        assert_eq!(window_start(MON, Some(14)), w("14:30"));
        assert_eq!(window_parts(MON), (MON, None));
        assert_eq!(window_start(MON, None), MON);
        assert!(w("00:00") > FIRST_HOUR);
        assert_eq!(
            Window::Hour.reset_at(&at(MON, "14:30"), four),
            at(MON, "15:00")
        );
        assert_eq!(
            Window::Hour.reset_at(&at(MON, "23:30"), four),
            at(MON + 1, "00:00")
        );
        // Nonsense from outside doesn't overflow.
        assert_eq!(window_start(i32::MAX, Some(23)), i32::MAX);
        window_start(i32::MIN, Some(0));
    }

    #[test]
    fn windows_start_at_day_start() {
        let four = TimeOfDay::from_hm(4, 0);
        assert_eq!(Window::Day.start(&at(MON, "03:59"), four), MON - 1);
        assert_eq!(Window::Day.start(&at(MON, "04:00"), four), MON);
        assert_eq!(
            Window::Day.reset_at(&at(MON, "12:00"), four),
            at(MON + 1, "04:00")
        );
        // Monday 03:00 still belongs to the previous week.
        assert_eq!(Window::Week.start(&at(MON, "03:00"), four), MON - 7);
        assert_eq!(Window::Week.start(&at(MON + 6, "23:00"), four), MON);
        assert_eq!(at(MON, "23:00").secs_until(&at(MON + 1, "04:00")), 5 * 3600);
    }
}
