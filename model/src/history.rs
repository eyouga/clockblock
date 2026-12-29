//! History ([ADR 0043](../../docs/adr/0043-history.md)): how long it is
//! kept, the stretches devices exchange, and how deleting cuts them. The
//! server and every device cut alike, so all end up with the same.

use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

use crate::away::AwayReason;
use crate::target::Target;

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

/// A stretch is never longer; more time is several.
pub const LONGEST_MS: i64 = 12 * 3_600_000;
pub const TITLE_CHARS: usize = 300;
pub const URL_CHARS: usize = 1000;

/// What a stretch says.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Kind", into = "Kind")]
pub enum What {
    /// This was in front of a source.
    Front(Target),
    /// Nobody was there ([ADR 0055](../../docs/adr/0055-away-log.md)).
    Away(AwayReason),
}

impl What {
    pub fn front(&self) -> Option<&Target> {
        match self {
            What::Front(t) => Some(t),
            What::Away(_) => None,
        }
    }

    pub fn is_away(&self) -> bool {
        self.front().is_none()
    }
}

impl From<Target> for What {
    fn from(t: Target) -> Self {
        What::Front(t)
    }
}

/// [`What`] on the wire: `Target` with one kind more.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
enum Kind {
    App { platform_id: String },
    Domain { host: String },
    Away { reason: AwayReason },
}

impl From<Kind> for What {
    fn from(k: Kind) -> Self {
        match k {
            Kind::App { platform_id } => Target::App { platform_id }.into(),
            Kind::Domain { host } => Target::Domain { host }.into(),
            Kind::Away { reason } => What::Away(reason),
        }
    }
}

impl From<What> for Kind {
    fn from(w: What) -> Self {
        match w {
            What::Front(Target::App { platform_id }) => Kind::App { platform_id },
            What::Front(Target::Domain { host }) => Kind::Domain { host },
            What::Away(reason) => Kind::Away { reason },
        }
    }
}

/// One app or site in front of one source of a device, or time nobody was
/// at the device, from start to end. Times are on the server's clock.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stretch {
    /// Chosen by the device that recorded it. With the start it names the
    /// stretch: a cut can leave two parts with one id.
    pub id: i64,
    pub source: String,
    pub start_ms: i64,
    /// Moves on while the stretch goes on.
    pub end_ms: i64,
    /// The device's offset from UTC then.
    pub offset_secs: i32,
    #[serde(flatten)]
    pub what: What,
    /// What its device calls the app: others may not have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Something deleted from the history: everything in a period that is over,
/// or less. Applying it twice, or late to a stretch that arrives after it,
/// comes to the same.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Forget {
    pub id: Uuid,
    /// Whose: the log of one device, or `None` for every device's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<Uuid>,
    pub from_ms: i64,
    /// Not after it was asked for: what comes later is kept.
    pub to_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// Keep what was in front and when, without titles and addresses.
    #[serde(default)]
    pub titles_only: bool,
}

impl Forget {
    /// Whether it changes a stretch in `log`.
    pub fn touches(&self, log: Uuid, what: &What, start_ms: i64, end_ms: i64) -> bool {
        self.log.is_none_or(|l| l == log)
            && (self.target.is_none() || self.target.as_ref() == what.front())
            && !(self.titles_only && what.is_away())
            && start_ms < self.to_ms
            && end_ms > self.from_ms
    }

    /// What is left of a stretch in `log`, as up to three parts: before
    /// the period, in it (without its texts, for `titles_only`), after it.
    pub fn cut(&self, log: Uuid, s: Stretch) -> Vec<Stretch> {
        if !self.touches(log, &s.what, s.start_ms, s.end_ms) {
            return vec![s];
        }
        let (from, to) = (self.from_ms.max(s.start_ms), self.to_ms.min(s.end_ms));
        let part = |start_ms, end_ms| Stretch {
            start_ms,
            end_ms,
            ..s.clone()
        };
        let inside = self.titles_only.then(|| Stretch {
            title: None,
            url: None,
            ..part(from, to)
        });
        [
            Some(part(s.start_ms, from)),
            inside,
            Some(part(to, s.end_ms)),
        ]
        .into_iter()
        .flatten()
        .filter(|p| p.start_ms < p.end_ms)
        .collect()
    }
}

/// What is left of a stretch after all of `forgets`.
pub fn cut_all(forgets: &[Forget], log: Uuid, s: Stretch) -> Vec<Stretch> {
    forgets.iter().fold(vec![s], |parts, f| {
        parts.into_iter().flat_map(|p| f.cut(log, p)).collect()
    })
}

/// Stretches in one request, and in one answer.
pub const MAX_STRETCHES: usize = 1000;
/// Deletions in one request.
pub const MAX_FORGETS: usize = 100;

/// What an account shares between its devices, and for how long.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Status {
    /// The user's choice; `None` until they made one.
    pub detail: Option<Keep>,
    pub titles: bool,
    /// The admin's limits: the shorter one counts.
    pub max_detail: Keep,
    pub titles_allowed: bool,
    /// What the server deletes by today. Longer than the limits while a
    /// shorter one can still be put back.
    pub kept: Keep,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortens_at_ms: Option<i64>,
    /// The server takes away stretches. One that says nothing would refuse
    /// a request with any.
    #[serde(default)]
    pub away: bool,
    /// Grows with every change.
    pub version: i64,
    /// Another value than before: send again what there is.
    pub epoch: Uuid,
}

impl Status {
    /// How much may be sent.
    pub fn limit(&self) -> Keep {
        self.detail.map_or(Keep::Off, |d| d.min(self.max_detail))
    }

    pub fn takes_titles(&self) -> bool {
        self.titles && self.titles_allowed
    }
}

/// The user's choice; the first one is their yes. Left out: as it was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Configure {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Keep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titles: Option<bool>,
}

/// `POST /api/v1/history` (proto/openapi.yaml).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Request {
    /// The sender's log: what this installation records. It keeps its id
    /// when the device enrolls again.
    pub log: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configure: Option<Configure>,
    #[serde(default)]
    pub forget: Vec<Forget>,
    #[serde(default)]
    pub stretches: Vec<Stretch>,
    /// `next` of the last answer the device kept; 0 at first.
    #[serde(default)]
    pub after: i64,
    /// The device keeps nothing older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<i64>,
    /// The device knows away stretches. One that doesn't would count time
    /// away as use: it gets the others with that time cut out.
    #[serde(default)]
    pub away: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Answer {
    pub status: Status,
    pub server_time_ms: i64,
    pub logs: Vec<LogInfo>,
    /// To apply before keeping `stretches`.
    pub forget: Vec<Forget>,
    /// Of the other devices.
    #[serde(deserialize_with = "known")]
    pub stretches: Vec<LogStretch>,
    /// To ask with next time.
    pub next: i64,
    /// There is more already.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LogInfo {
    pub log: Uuid,
    /// The device's.
    pub name: String,
    pub platform: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LogStretch {
    pub log: Uuid,
    #[serde(flatten)]
    pub stretch: Stretch,
}

/// Leaves out what this version can't read (a newer server's kind of
/// target), instead of refusing the rest.
fn known<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<LogStretch>, D::Error> {
    let all = <Vec<serde_json::Value> as serde::Deserialize>::deserialize(d)?;
    let read = all.into_iter().map(serde_json::from_value);
    Ok(read.filter_map(Result::ok).collect())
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

    const ME: Uuid = Uuid::from_u128(1);
    const OTHER: Uuid = Uuid::from_u128(2);

    fn stretch(start_ms: i64, end_ms: i64) -> Stretch {
        Stretch {
            id: 7,
            source: "macos".into(),
            start_ms,
            end_ms,
            offset_secs: 3600,
            what: Target::app("com.example.mail").into(),
            name: Some("Mail".into()),
            title: Some("Inbox".into()),
            url: None,
        }
    }

    fn forget(from_ms: i64, to_ms: i64) -> Forget {
        Forget {
            id: Uuid::nil(),
            log: None,
            from_ms,
            to_ms,
            target: None,
            titles_only: false,
        }
    }

    fn times(parts: &[Stretch]) -> Vec<(i64, i64)> {
        parts.iter().map(|p| (p.start_ms, p.end_ms)).collect()
    }

    #[test]
    fn deleting_a_period_cuts_what_reaches_into_it() {
        let cut = |f: Forget| times(&f.cut(ME, stretch(10, 20)));
        assert_eq!(cut(forget(0, 30)), []);
        assert_eq!(cut(forget(10, 20)), []);
        assert_eq!(cut(forget(0, 15)), [(15, 20)]);
        assert_eq!(cut(forget(15, 30)), [(10, 15)]);
        assert_eq!(cut(forget(12, 15)), [(10, 12), (15, 20)]);
        assert_eq!(cut(forget(20, 30)), [(10, 20)], "only touching it");
        assert_eq!(cut(forget(0, 10)), [(10, 20)]);
    }

    #[test]
    fn deletes_only_what_it_names() {
        let all = [(10, 20)];
        let of = |log| Forget {
            log: Some(log),
            ..forget(0, 30)
        };
        assert_eq!(times(&of(OTHER).cut(ME, stretch(10, 20))), all);
        assert_eq!(times(&of(ME).cut(ME, stretch(10, 20))), []);
        let target = |id| Forget {
            target: Some(Target::app(id)),
            ..forget(0, 30)
        };
        assert_eq!(times(&target("org.other").cut(ME, stretch(10, 20))), all);
        assert_eq!(
            times(&target("com.example.mail").cut(ME, stretch(10, 20))),
            []
        );
        // An app that is deleted leaves the time away, a period doesn't.
        let away = Stretch {
            what: What::Away(AwayReason::NoInput),
            ..stretch(10, 20)
        };
        assert_eq!(
            times(&target("com.example.mail").cut(ME, away.clone())),
            all
        );
        assert_eq!(times(&forget(12, 30).cut(ME, away)), [(10, 12)]);
        let titles = Forget {
            titles_only: true,
            ..forget(12, 15)
        };
        let left = titles.cut(ME, stretch(10, 20));
        assert_eq!(times(&left), [(10, 12), (12, 15), (15, 20)]);
        let kept: Vec<_> = left.iter().map(|p| p.title.is_some()).collect();
        assert_eq!(kept, [true, false, true]);
        assert_eq!(left[1].name.as_deref(), Some("Mail"));
    }

    #[test]
    fn stretches_read_as_the_protocol_writes_them() {
        let text = r#"{"id":7,"source":"zen","start_ms":1,"end_ms":2,"offset_secs":0,
            "kind":"domain","host":"example.org","later":true}"#;
        let s: Stretch = serde_json::from_str(text).unwrap();
        assert_eq!(s.what, Target::domain("example.org").into());
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["kind"], "domain");
        assert!(v.get("title").is_none(), "{v}");
        let text = r#"{"id":8,"source":"macos","start_ms":1,"end_ms":2,"offset_secs":0,
            "kind":"away","reason":"screen_off"}"#;
        let s: Stretch = serde_json::from_str(text).unwrap();
        assert_eq!(s.what, What::Away(AwayReason::ScreenOff));
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::from_str::<serde_json::Value>(text).unwrap()
        );
    }

    #[test]
    fn an_answer_with_something_new_in_it_is_read() {
        let nil = Uuid::nil();
        let of = |kind: &str| {
            serde_json::json!({ "log": nil, "id": 1, "source": "x", "start_ms": 1, "end_ms": 2,
                                "offset_secs": 0, "kind": kind, "host": "example.org" })
        };
        let a: Answer = serde_json::from_value(serde_json::json!({
            "status": { "detail": "2y", "titles": true, "max_detail": "90d",
                        "titles_allowed": false, "kept": "2y", "version": 3, "epoch": nil },
            "server_time_ms": 0, "logs": [], "forget": [], "next": 3, "more": false,
            "stretches": [of("domain"), of("television"), of("away")], "later": 1,
        }))
        .unwrap();
        assert_eq!(a.stretches.len(), 1);
        assert_eq!(a.status.limit(), Keep::Days(90));
        assert!(!a.status.takes_titles());
        assert!(!a.status.away, "an older server doesn't say");
    }

    proptest::proptest! {
        /// Order and repetition don't matter: devices hear of deletions at
        /// different times.
        #[test]
        fn the_order_of_deletions_does_not_matter(
            spans in proptest::collection::vec(
                (0i64..60, 1i64..30, proptest::bool::ANY), 0..5),
            start in 0i64..60, len in 1i64..40,
        ) {
            let forgets: Vec<Forget> = spans
                .iter()
                .map(|(f, l, titles_only)| Forget {
                    titles_only: *titles_only,
                    ..forget(*f, f + l)
                })
                .collect();
            let twice: Vec<Forget> =
                forgets.iter().rev().chain(&forgets).cloned().collect();
            // The same parts: each is known by its start.
            let parts = |forgets: &[Forget]| {
                let mut p = cut_all(forgets, ME, stretch(start, start + len));
                p.sort_by_key(|p| p.start_ms);
                p
            };
            proptest::prop_assert_eq!(parts(&forgets), parts(&twice));
            // At each moment: nothing, or whether its title is left.
            let at = |forgets: &[Forget], t: i64| {
                let parts = cut_all(forgets, ME, stretch(start, start + len));
                let here: Vec<bool> = parts
                    .iter()
                    .filter(|p| (p.start_ms..p.end_ms).contains(&t))
                    .map(|p| p.title.is_some())
                    .collect();
                assert!(here.len() < 2, "parts overlap: {parts:?}");
                here.first().copied()
            };
            for t in start..start + len {
                let hit = |titles: bool| spans.iter()
                    .any(|(f, l, o)| *o == titles && (*f..f + l).contains(&t));
                let expected = if hit(false) { None } else { Some(!hit(true)) };
                proptest::prop_assert_eq!(at(&forgets, t), expected);
                proptest::prop_assert_eq!(at(&twice, t), expected);
            }
        }
    }
}
