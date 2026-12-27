use std::sync::Arc;

use clockblock_model::history::{LogInfo, Stretch};
use clockblock_model::time::FakeClock;
use uuid::Uuid;

use super::*;
use crate::engine::timeline::{Deletion, Shown, TimelineChange};

/// 2026-12-14 (Monday) 10:00 in Paris (UTC+1).
const START: i64 = 1_797_238_800_000;
const DAY: i32 = 20_801;
const ZEN: &str = "app.zen-browser.zen";
const MIN: i64 = 60_000;

/// xorshift: the same lives in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below.unsigned_abs()) as i64
    }
}

fn open(store: Store, clock: &Arc<FakeClock>) -> Engine {
    let c: Arc<dyn Clock> = clock.clone();
    Engine::open(store, c, Box::new(|_| 3600), EngineConfig::default()).unwrap()
}

fn new() -> (Arc<FakeClock>, Engine) {
    let clock = Arc::new(FakeClock::new(UnixMillis(START)));
    let e = open(Store::in_memory().unwrap(), &clock);
    (clock, e)
}

fn time_of(st: &ScreenTime, id: &str) -> u64 {
    let of = |t: &&TargetTime| match &t.target {
        Target::App { platform_id } => platform_id == id,
        Target::Domain { host } => host == id,
    };
    let mut all = st.apps.iter().chain(&st.domains);
    all.find(of).map_or(0, |t| t.secs)
}

fn spend(clock: &FakeClock, e: &mut Engine, what: &[(&str, Target)], secs: u64) {
    for _ in 0..secs {
        for (source, target) in what {
            e.report_activity(ActivityReport {
                source: (*source).into(),
                kind: SourceKind::App,
                state: ActivityState::Active,
                targets: vec![Shown::from(target.clone())],
            })
            .unwrap();
        }
        clock.advance(Duration::from_secs(1));
        e.tick().unwrap();
    }
    for (source, _) in what {
        e.report_activity(ActivityReport {
            source: (*source).into(),
            kind: SourceKind::App,
            state: ActivityState::Afk,
            targets: vec![],
        })
        .unwrap();
    }
}

/// A stretch of another device, `from..to` minutes after 09:00 yesterday.
fn copy(id: i64, app: &str, from: i64, to: i64) -> Stretch {
    let nine = START - 25 * 60 * MIN;
    Stretch {
        id,
        source: "android".into(),
        start_ms: nine + from * MIN,
        end_ms: nine + to * MIN,
        offset_secs: 3600,
        target: Target::app(app),
        name: Some(app.to_uppercase()),
        title: None,
        url: None,
    }
}

#[test]
fn moments_on_two_devices_count_once() {
    let (clock, mut e) = new();
    let log = |n, name: &str| LogInfo {
        log: Uuid::from_u128(n),
        name: name.into(),
        platform: "android".into(),
    };
    let (a, b) = (log(7, "a"), log(8, "b"));
    for (l, s) in [
        (&a, copy(1, "chat", 10, 80)),
        (&b, copy(1, "chat", 50, 90)),
        (&b, copy(2, "game", 90, 95)),
    ] {
        let no = e.store.put_log(l).unwrap();
        e.store.put_copy(no, &s).unwrap();
    }
    spend(&clock, &mut e, &[("macos", Target::app("mail"))], 60);
    let st = e.screen_time(DAY - 1, DAY, Whose::All).unwrap();
    assert_eq!((st.days[0].secs, st.days[1].secs), (85 * 60, 60));
    assert_eq!((st.hours[9], st.hours[10]), (50 * 60, 35 * 60 + 60));
    assert_eq!((time_of(&st, "chat"), time_of(&st, "game")), (80 * 60, 300));
    assert_eq!(st.names["chat"], "CHAT");
    assert_eq!(st.first_day, Some(DAY - 1));
    let of: Vec<u64> = st.devices.iter().map(|d| d.secs).collect();
    assert_eq!(of, [60, 70 * 60, 45 * 60]);
    // The timeline says the same.
    let t = e.timeline(DAY - 1, 0, Whose::All).unwrap();
    assert_eq!(t.secs, st.days[0].secs);

    // One of them only: the devices to choose from stay.
    let st = e.screen_time(DAY - 1, DAY, Whose::Other(b.log)).unwrap();
    assert_eq!((st.total_secs, time_of(&st, "chat")), (45 * 60, 40 * 60));
    assert_eq!(st.devices.len(), 3);
    let st = e.screen_time(DAY - 1, DAY, Whose::This).unwrap();
    assert_eq!((st.total_secs, st.first_day), (60, Some(DAY)));
    assert!(e.screen_time(DAY, DAY, Whose::Other(Uuid::nil())).is_err());
}

#[test]
fn what_has_no_category_is_unsorted() {
    let (clock, mut e) = new();
    let unsorted = |st: &ScreenTime| -> Vec<String> {
        let all = st.apps.iter().chain(&st.domains);
        let mut ids: Vec<String> = all
            .filter(|t| t.unsorted)
            .map(|t| match &t.target {
                Target::App { platform_id } => platform_id.clone(),
                Target::Domain { host } => host.clone(),
            })
            .collect();
        ids.sort();
        ids
    };
    // Another device, whose browser says nothing about sites.
    let phone = LogInfo {
        log: Uuid::from_u128(7),
        name: "phone".into(),
        platform: "android".into(),
    };
    let no = e.store.put_log(&phone).unwrap();
    e.store.put_copy(no, &copy(1, ZEN, 0, 10)).unwrap();

    // Before any site, this device's browser is like any app.
    spend(&clock, &mut e, &[("macos", Target::app(ZEN))], 10);
    let st = e.screen_time(DAY, DAY, Whose::This).unwrap();
    assert_eq!((unsorted(&st), st.unsorted_secs), (vec![ZEN.into()], 10));

    let zen = ("macos", Target::app(ZEN));
    spend(
        &clock,
        &mut e,
        &[zen.clone(), ("zen", Target::domain("a.org"))],
        60,
    );
    spend(&clock, &mut e, &[zen, ("zen", Target::domain("b.org"))], 30);
    // Two at once count once.
    let both = [
        ("macos", Target::app("mail")),
        ("zen", Target::domain("b.org")),
    ];
    spend(&clock, &mut e, &both, 20);
    let st = e.screen_time(DAY, DAY, Whose::This).unwrap();
    assert_eq!(unsorted(&st), ["a.org", "b.org", "mail"]);
    assert_eq!((st.unsorted_secs, st.total_secs), (110, 120));

    // Sorting covers the past.
    let sorted = r#"
format: clockblock.bundle/v1
owner: { kind: personal }
categories:
  - id: reading
    matchers:
      - { kind: domain, pattern: a.org }
      - { kind: app_id, pattern: mail }
"#;
    e.apply_bundle(sorted).unwrap();
    let st = e.screen_time(DAY, DAY, Whose::This).unwrap();
    assert_eq!(
        (unsorted(&st), st.unsorted_secs),
        (vec!["b.org".into()], 50)
    );
    let st = e.screen_time(DAY - 1, DAY, Whose::All).unwrap();
    assert_eq!(unsorted(&st), [ZEN, "b.org"]);
    assert_eq!(st.unsorted_secs, 10 * 60 + 50);
}

#[test]
fn a_night_belongs_to_the_day_before() {
    let (_, mut e) = new();
    let no = e
        .store
        .put_log(&LogInfo {
            log: Uuid::from_u128(7),
            name: "phone".into(),
            platform: "android".into(),
        })
        .unwrap();
    // 23:30 to 05:30, over midnight and the day's start at 04:00.
    let night = copy(1, "video", (14 * 60) + 30, (20 * 60) + 30);
    e.store.put_copy(no, &night).unwrap();
    let st = e.screen_time(DAY - 1, DAY, Whose::All).unwrap();
    let half = 30 * 60;
    assert_eq!((st.days[0].secs, st.days[1].secs), (9 * half, 3 * half));
    assert_eq!(
        (st.hours[23], st.hours[0], st.hours[5]),
        (half, 2 * half, half)
    );
}

#[test]
fn no_timeline_no_screen_time() {
    let (clock, mut e) = new();
    spend(&clock, &mut e, &[("macos", Target::app("mail"))], 60);
    let st = e.screen_time(DAY, DAY, Whose::All).unwrap();
    assert_eq!((st.total_secs, st.recording), (60, true));
    // Deleting takes it out of both.
    e.delete_timeline(&Deletion::default()).unwrap();
    assert_eq!(e.screen_time(DAY, DAY, Whose::All).unwrap().total_secs, 0);
    let off = TimelineChange {
        keep: Some(Keep::Off),
        ..TimelineChange::default()
    };
    e.set_timeline(off).unwrap();
    spend(&clock, &mut e, &[("macos", Target::app("mail"))], 60);
    let st = e.screen_time(DAY, DAY, Whose::All).unwrap();
    assert_eq!((st.total_secs, st.recording), (0, false));
}

/// Both ways of counting, on the same life.
#[test]
fn agrees_with_the_hourly_totals() {
    for seed in 1..=20 {
        let mut d = Dice(seed * 104_729);
        let clock = Arc::new(FakeClock::new(UnixMillis(START + 50 * MIN)));
        let mut e = open(Store::in_memory().unwrap(), &clock);
        for _ in 0..40 {
            let mut now = Vec::new();
            if d.roll(5) > 0 {
                now.push((
                    "macos",
                    Target::app(["mail", ZEN, "notes"][d.roll(3) as usize]),
                ));
            }
            if d.roll(2) > 0 {
                now.push((
                    "zen",
                    Target::domain(["a.org", "b.org"][d.roll(2) as usize]),
                ));
            }
            let secs = 1 + d.roll(90) as u64;
            spend(&clock, &mut e, &now, secs);
            if now.is_empty() {
                clock.advance(Duration::from_secs(secs));
                e.tick().unwrap();
            }
        }
        let st = e.screen_time(DAY, DAY, Whose::This).unwrap();
        let mut hours = [0; 24];
        for r in e.store.screen_time(DAY, DAY).unwrap() {
            if r.kind == "total" {
                hours[usize::from(r.hour)] += secs_between(0, r.ms);
            } else {
                assert_eq!(
                    time_of(&st, &r.id),
                    sum_of(&e, &r.id),
                    "seed {seed}: {}",
                    r.id
                );
            }
        }
        // The totals give a tick to the hour it ends in: a second at most.
        for (new, old) in st.hours.iter().zip(hours) {
            assert!(
                new.abs_diff(old) <= 1,
                "seed {seed}: {:?} {hours:?}",
                st.hours
            );
        }
        assert_eq!(st.total_secs, hours.iter().sum::<u64>(), "seed {seed}");
        assert!(st.total_secs > 600);
    }
}

fn sum_of(e: &Engine, id: &str) -> u64 {
    let rows = e.store.screen_time(DAY, DAY).unwrap();
    secs_between(0, rows.iter().filter(|r| r.id == id).map(|r| r.ms).sum())
}
