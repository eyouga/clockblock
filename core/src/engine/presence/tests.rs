use std::sync::Arc;

use clockblock_model::away::AwayReason::{Locked, NoInput, ScreenOff};
use clockblock_model::history::What;
use clockblock_model::level::Level;
use clockblock_model::time::{Clock, FakeClock, UnixMillis};

use super::super::*;
use super::*;
use crate::store::Store;

/// 2026-12-14 (Monday) 10:00 in Paris (UTC+1).
const START: i64 = 1_797_238_800_000;
const MIN: u64 = 60;

const RULES: &str = r#"
format: clockblock.bundle/v1
rules:
  - id: mail
    type: budget
    spec: { targets: [ { app: mail } ], limit: 10h, levels: strict }
  - id: videos
    type: budget
    spec: { targets: [ { domain: video.org } ], limit: 10h, levels: strict }
"#;

const DISPLAY: Rect = Rect {
    x: 0,
    y: 0,
    w: 1000,
    h: 800,
};
const RIGHT: Rect = Rect {
    x: 500,
    y: 0,
    w: 500,
    h: 800,
};

/// A Mac with a helper and a browser that report as the real ones do.
struct Mac {
    clock: Arc<FakeClock>,
    engine: Engine,
    /// When it was last touched.
    input: i64,
    hidden: Option<AwayReason>,
    front: Shown,
    tab: Option<Shown>,
    playing: Vec<Playing>,
    windows: Vec<ScreenWindow>,
    /// No helper: the browser speaks for the device.
    alone: bool,
}

fn open(store: Store, clock: &Arc<FakeClock>) -> Engine {
    let c: Arc<dyn Clock> = clock.clone();
    Engine::open(store, c, Box::new(|_| 3600), EngineConfig::default()).unwrap()
}

fn page(host: &str) -> Shown {
    Shown {
        title: Some(format!("{host} says")),
        ..Shown::from(Target::domain(host))
    }
}

fn video(active: bool, window: Option<Rect>) -> Playing {
    Playing {
        active,
        window,
        ..Playing::from(page("video.org"))
    }
}

fn browser_at(at: Rect, floating: bool) -> ScreenWindow {
    ScreenWindow {
        at,
        app: Some("app.zen-browser.zen".into()),
        floating,
    }
}

impl Mac {
    fn new() -> Self {
        let clock = Arc::new(FakeClock::new(UnixMillis(START)));
        let mut engine = open(Store::in_memory().unwrap(), &clock);
        engine.apply_bundle(RULES).unwrap();
        let mut m = Mac {
            engine,
            clock,
            input: START,
            hidden: None,
            front: Shown {
                title: Some("Inbox".into()),
                ..Shown::from(Target::app("mail"))
            },
            tab: None,
            playing: Vec::new(),
            windows: Vec::new(),
            alone: false,
        };
        m.report();
        m
    }

    fn now(&self) -> i64 {
        self.clock.now().wall.0
    }

    fn report(&mut self) {
        let idle = (self.now() - self.input) as u64;
        let state = if idle >= 180_000 || self.hidden.is_some() {
            ActivityState::Afk
        } else {
            ActivityState::Active
        };
        if !self.alone {
            self.engine
                .report_activity(ActivityReport {
                    source: "macos".into(),
                    state,
                    targets: vec![self.front.clone()],
                    idle_ms: Some(idle),
                    away: self.hidden,
                    screens: Some(Screens {
                        displays: vec![DISPLAY],
                        windows: self.windows.clone(),
                    }),
                    ..ActivityReport::default()
                })
                .unwrap();
        }
        self.engine
            .report_activity(ActivityReport {
                source: "zen".into(),
                kind: SourceKind::Browser,
                state,
                targets: self.tab.iter().cloned().collect(),
                idle_ms: Some(idle),
                away: self.hidden,
                playing: self.playing.clone(),
                ..ActivityReport::default()
            })
            .unwrap();
    }

    /// Time passes, with nobody touching anything.
    fn wait(&mut self, secs: u64) {
        for i in 1..=secs {
            self.clock.advance(Duration::from_secs(1));
            self.engine.tick().unwrap();
            if i % 5 == 0 {
                self.report();
            }
        }
    }

    fn touch(&mut self) {
        self.input = self.now();
        self.report();
    }

    /// Someone at work.
    fn work(&mut self, secs: u64) {
        for i in 0..secs {
            if i % 5 == 0 {
                self.touch();
            }
            self.wait(1);
        }
        self.touch();
    }

    fn hide(&mut self, reason: AwayReason) {
        self.hidden = Some(reason);
        self.report();
    }

    fn unhide(&mut self) {
        self.hidden = None;
        self.report();
    }

    /// The wall clock goes on, the device doesn't.
    fn sleep(&mut self, secs: u64) {
        let to = self.now() + secs as i64 * 1000;
        self.clock.set_wall(UnixMillis(to));
    }

    /// `(reason, from, to)` in seconds.
    fn away(&mut self) -> Vec<(AwayReason, i64, i64)> {
        self.engine.flush().unwrap();
        let rows = self.engine.store.stretches(0, i64::MAX).unwrap();
        let secs = |ms| (ms - START) / 1000;
        rows.iter()
            .filter_map(|r| match r.what {
                What::Away(reason) => Some((reason, secs(r.start_ms), secs(r.end_ms))),
                What::Front(_) => None,
            })
            .collect()
    }

    fn day(&mut self) -> Timeline {
        let today = self.engine.today();
        self.engine.timeline(today, 0, Whose::This).unwrap()
    }

    /// Screen Time today, on everything, an app or a site.
    fn screen(&mut self, what: &str) -> u64 {
        let today = self.engine.today();
        let s = self.engine.screen_time(today, today, Whose::This).unwrap();
        if what == "all" {
            return s.total_secs;
        }
        let of = |t: &&TargetTime| match &t.target {
            Target::App { platform_id } => platform_id == what,
            Target::Domain { host } => host == what,
        };
        s.apps
            .iter()
            .chain(&s.domains)
            .find(of)
            .map_or(0, |t| t.secs)
    }

    /// What a budget counts, and the sure part of it.
    fn budget(&self, rule: &str) -> (u64, u64) {
        let status = self.engine.status();
        let used = status.budgets.iter().find(|b| b.rule == rule).unwrap();
        let l = self.engine.store.lineage(rule).unwrap();
        let own = |(k, u): (&WindowKey, &WindowUsage)| (k.0 == l).then_some(u.own.used.as_secs());
        let sure = self.engine.usage.iter().find_map(own).unwrap_or(0);
        (used.used_secs, sure)
    }
}

#[test]
fn reading_for_a_while_is_use() {
    let mut m = Mac::new();
    m.work(10 * MIN);
    m.wait(170);
    // Counted for blocking, but not yet sure.
    assert_eq!(m.budget("mail"), (770, 600));
    m.touch();
    assert_eq!(m.budget("mail"), (770, 770));
    m.work(MIN);
    // Recorded, but too short to be away.
    assert_eq!(m.away(), [(NoInput, 600, 770)]);
    assert_eq!(m.screen("mail"), 830);
    assert!(m.day().away.is_empty());
}

#[test]
fn the_minutes_before_someone_left_do_not_count() {
    let mut m = Mac::new();
    m.work(10 * MIN);
    m.wait(179);
    assert_eq!(m.budget("mail"), (779, 600));
    assert!(m.engine.status().budgets[0].counting);
    m.wait(1);
    assert_eq!(m.budget("mail"), (600, 600));
    assert!(!m.engine.status().budgets[0].counting);
    m.wait(10 * MIN);
    assert_eq!(m.screen("mail"), 600, "still away");
    m.touch();
    m.work(MIN);
    assert_eq!(m.away(), [(NoInput, 600, 1380)]);
    assert_eq!(m.budget("mail"), (660, 660));
    assert_eq!(m.screen("mail"), 660);
    let day = m.day();
    let blocks: Vec<_> = day.blocks.iter().map(|b| (b.start_ms, b.secs)).collect();
    assert_eq!(blocks, [(START, 600), (START + 1_380_000, 60)]);
    // What was in front kept its title: nothing was cut when recording.
    assert_eq!(day.blocks[1].lines[0].title.as_deref(), Some("Inbox"));
    assert_eq!(
        day.away,
        [AwayBlock {
            device: "this".into(),
            reason: NoInput,
            start_ms: START + 600_001,
            end_ms: START + 1_380_000,
            secs: 780,
        }]
    );
}

#[test]
fn a_touch_between_two_short_times_ends_the_first() {
    let mut m = Mac::new();
    m.work(MIN);
    for _ in 0..3 {
        m.wait(100);
        m.touch();
    }
    assert_eq!(m.away().len(), 3);
    assert_eq!((m.screen("mail"), m.budget("mail").1), (360, 360));
}

#[test]
fn what_counts_as_away_can_change_for_the_past() {
    let mut m = Mac::new();
    m.work(MIN);
    m.wait(4 * MIN);
    m.touch();
    m.work(MIN);
    let after = |secs| TimelineChange {
        away_after_secs: Some(secs),
        ..TimelineChange::default()
    };
    assert_eq!(m.screen("mail"), 120);
    m.engine.set_timeline(after(5 * MIN)).unwrap();
    assert_eq!(m.screen("mail"), 360);
    assert_eq!(m.engine.timeline_settings().unwrap().away_after_secs, 300);
    // A view doesn't loosen a budget.
    assert_eq!(m.budget("mail").0, 120);
    m.engine.set_timeline(after(MIN)).unwrap();
    assert_eq!(m.screen("mail"), 120);
    for wrong in [0, 59, 3601, u64::MAX] {
        assert!(m.engine.set_timeline(after(wrong)).is_err());
    }
    let store = std::mem::replace(&mut m.engine.store, Store::in_memory().unwrap());
    let again = open(store, &m.clock);
    assert_eq!(again.timeline_settings().unwrap().away_after_secs, 60);
}

#[test]
fn locked_is_away_at_once_until_unlocked() {
    let mut m = Mac::new();
    m.work(MIN);
    m.hide(Locked);
    m.wait(20);
    // The screen goes off, and on again to type the password.
    m.hide(ScreenOff);
    m.wait(20);
    m.hide(Locked);
    m.touch();
    m.wait(20);
    assert_eq!(m.budget("mail"), (60, 60));
    m.unhide();
    m.work(30);
    assert_eq!(m.away(), [(Locked, 60, 120)], "the first reason stays");
    assert_eq!((m.screen("mail"), m.budget("mail").1), (90, 90));
    // Nothing was in front meanwhile.
    let rows = m.engine.store.stretches(0, i64::MAX).unwrap();
    let front: Vec<_> = rows.iter().filter(|r| !r.what.is_away()).collect();
    assert_eq!(front.len(), 2);
}

#[test]
fn a_screen_that_goes_off_by_itself_was_left_before() {
    let mut m = Mac::new();
    m.work(MIN);
    m.wait(2 * MIN);
    assert_eq!(m.budget("mail"), (180, 60));
    m.hide(ScreenOff);
    assert_eq!(m.budget("mail"), (60, 60));
    m.wait(MIN);
    m.unhide();
    assert_eq!(m.away(), [(NoInput, 60, 180), (ScreenOff, 180, 240)]);
    assert_eq!(m.screen("mail"), 60);
    // Whoever locks it was there until then.
    m.touch();
    m.wait(2 * MIN);
    m.input = m.now();
    m.hide(Locked);
    assert_eq!((m.screen("mail"), m.budget("mail").1), (180, 180));
}

#[test]
fn away_lasts_until_someone_is_back() {
    let mut m = Mac::new();
    m.work(MIN);
    m.hide(ScreenOff);
    m.wait(30);
    m.sleep(8 * 3600);
    m.wait(2);
    m.unhide();
    m.work(10);
    let night = 60 + 32 + 8 * 3600;
    assert_eq!(m.away(), [(ScreenOff, 60, night)]);
    // Asleep without a word: a gap that says nothing.
    m.sleep(3600);
    m.touch();
    m.work(10);
    assert_eq!(m.away().len(), 1);
    assert_eq!(m.screen("mail"), 80);
    // The last input is from before the lock: away begins at the return.
    m.hide(Locked);
    m.wait(5 * MIN);
    m.unhide();
    m.wait(4 * MIN);
    let from = night + 10 + 3600 + 10 + 300;
    assert_eq!(m.away()[2], (NoInput, from, from + 240));
}

#[test]
fn a_long_absence_is_several_stretches_and_one_block() {
    let mut m = Mac::new();
    m.work(10);
    m.hide(ScreenOff);
    m.sleep(30 * 3600);
    m.unhide();
    m.touch();
    let twelve = 12 * 3600;
    assert_eq!(
        m.away(),
        [
            (ScreenOff, 10, 10 + twelve),
            (ScreenOff, 10 + twelve, 10 + 2 * twelve),
            (ScreenOff, 10 + 2 * twelve, 10 + 30 * 3600),
        ]
    );
    let day = m.day();
    assert_eq!(day.away.len(), 1);
    assert_eq!(day.away[0].end_ms, m.now());
}

#[test]
fn a_restart_ends_it_at_the_last_word() {
    let mut m = Mac::new();
    m.work(10);
    m.hide(Locked);
    m.wait(5 * MIN);
    m.engine.flush().unwrap();
    let store = std::mem::replace(&mut m.engine.store, Store::in_memory().unwrap());
    m.sleep(3600);
    m.engine = open(store, &m.clock);
    m.report();
    m.wait(MIN);
    m.unhide();
    let again = 10 + 300 + 3600;
    assert_eq!(m.away(), [(Locked, 10, 310), (Locked, again, again + 60)]);
}

#[test]
fn deleted_time_away_does_not_come_back() {
    let mut m = Mac::new();
    m.work(MIN);
    m.wait(10 * MIN);
    m.engine
        .delete_timeline(&Deletion {
            whose: Whose::All,
            ..Deletion::default()
        })
        .unwrap();
    assert!(m.away().is_empty());
    m.wait(5 * MIN);
    m.touch();
    assert_eq!(m.away(), [(NoInput, 660, 960)]);
}

#[test]
fn a_deletion_elsewhere_leaves_time_away_whole() {
    let mut m = Mac::new();
    m.work(10 * MIN);
    m.wait(2 * MIN);
    let of = |from: i64, to: i64| Deletion {
        from_ms: Some(START + from * 1000),
        to_ms: Some(START + to * 1000),
        ..Deletion::default()
    };
    // Too short to count by itself, so it must not be split.
    m.engine.delete_timeline(&of(100, 200)).unwrap();
    m.wait(2 * MIN);
    m.touch();
    assert_eq!(m.away(), [(NoInput, 600, 840)]);
    assert_eq!(m.screen("mail"), 500);
    // One that reaches into it takes its part.
    m.wait(6 * MIN);
    m.engine.delete_timeline(&of(1000, 1010)).unwrap();
    m.wait(10);
    m.touch();
    let left = [(840, 1000), (1010, 1200), (1200, 1210)];
    assert_eq!(m.away()[1..], left.map(|(from, to)| (NoInput, from, to)));
}

#[test]
fn a_video_in_front_shows_that_someone_is_there() {
    let mut m = Mac::new();
    m.tab = Some(page("video.org"));
    m.front = Target::app("app.zen-browser.zen").into();
    let mut playing = video(true, None);
    playing.focused = true;
    m.playing = vec![playing];
    m.work(10);
    m.wait(30 * MIN);
    assert_eq!(m.budget("videos"), (1810, 1810));
    assert!(m.away().is_empty());
    // It ends, and nobody does anything: away since then.
    m.playing.clear();
    m.report();
    m.wait(5 * MIN);
    assert_eq!(m.away(), [(NoInput, 1810, 2110)]);
    assert_eq!(m.budget("videos"), (1810, 1810));
    assert_eq!((m.screen("video.org"), m.screen("all")), (1810, 1810));
    // Or it begins by itself: from then on.
    m.playing = vec![Playing {
        focused: true,
        ..video(true, None)
    }];
    m.report();
    m.wait(MIN);
    assert_eq!(m.away(), [(NoInput, 1810, 2110)]);
    assert_eq!(m.screen("video.org"), 1870);
    // Locked, whatever plays.
    m.hide(Locked);
    m.wait(MIN);
    assert_eq!((m.screen("video.org"), m.budget("videos").0), (1870, 1870));
}

#[test]
fn music_in_a_tab_behind_says_nothing() {
    let mut m = Mac::new();
    m.playing = vec![video(false, Some(RIGHT))];
    m.windows = vec![browser_at(RIGHT, false)];
    m.work(MIN);
    m.wait(10 * MIN);
    assert_eq!((m.budget("videos").0, m.screen("video.org")), (0, 0));
    assert_eq!((m.budget("mail").0, m.screen("all")), (60, 60));
    // Nor from an extension that doesn't say which tab it is.
    m.playing.clear();
    m.report();
    m.engine
        .report_activity(ActivityReport {
            source: "zen".into(),
            kind: SourceKind::Browser,
            state: ActivityState::BackgroundMedia,
            targets: vec![page("video.org")],
            ..ActivityReport::default()
        })
        .unwrap();
    m.clock.advance(Duration::from_secs(4));
    m.engine.tick().unwrap();
    assert_eq!((m.budget("videos").0, m.screen("video.org")), (0, 0));
}

#[test]
fn a_video_beside_the_work_counts_if_it_can_be_seen() {
    let mut m = Mac::new();
    m.playing = vec![video(true, Some(RIGHT))];
    assert!(m.engine.wants_windows().is_empty());
    m.report();
    assert!(!m.engine.wants_windows().is_empty());
    m.windows = vec![browser_at(RIGHT, false)];
    m.work(MIN);
    assert_eq!((m.budget("mail").1, m.budget("videos").1), (60, 60));
    let seen = (m.screen("mail"), m.screen("video.org"), m.screen("all"));
    assert_eq!(seen, (60, 60, 60), "at once, counted once");
    m.wait(10 * MIN);
    assert_eq!(m.budget("videos"), (660, 660));
    // Another window over it.
    let mail = ScreenWindow {
        app: None,
        ..browser_at(DISPLAY, false)
    };
    m.windows.insert(0, mail);
    m.touch();
    m.work(MIN);
    assert_eq!((m.budget("mail").1, m.budget("videos").1), (720, 660));
    assert_eq!(m.day().blocks.len(), 2);
}

#[test]
fn a_floating_video_counts_if_it_is_clear_which() {
    let mut m = Mac::new();
    m.playing = vec![video(false, None)];
    let corner = Rect {
        x: 700,
        y: 600,
        w: 300,
        h: 200,
    };
    m.windows = vec![browser_at(corner, true), browser_at(DISPLAY, false)];
    m.work(MIN);
    m.wait(10 * MIN);
    assert_eq!((m.budget("mail").1, m.budget("videos").1), (660, 660));
    // Two that play: someone is there, but which site is it?
    m.playing.push(Playing::from(page("radio.org")));
    m.report();
    m.wait(10 * MIN);
    assert_eq!((m.budget("mail").1, m.budget("videos").1), (1260, 660));
    assert_eq!(m.screen("radio.org"), 0);
    assert!(m.away().is_empty());
    // Pushed off the screen, it shows nothing to anyone.
    m.windows[0].at.x = 990;
    m.report();
    m.wait(10 * MIN);
    assert_eq!(m.budget("mail").1, 1260);
    assert_eq!(m.away(), [(NoInput, 1260, 1860)]);
}

#[test]
fn a_browser_speaks_where_nothing_else_does() {
    let mut m = Mac::new();
    m.alone = true;
    m.tab = Some(page("video.org"));
    // The helper is given up on first.
    m.work(30);
    m.wait(10 * MIN);
    m.touch();
    assert_eq!(m.away(), [(NoInput, 30, 630)]);
    let (used, sure) = m.budget("videos");
    assert_eq!((used, sure, m.screen("video.org")), (30, 30, 30));
}

#[test]
fn a_block_does_not_wait_to_be_sure() {
    let mut m = Mac::new();
    let ten = RULES.replacen("limit: 10h", "limit: 10m", 1);
    m.engine.apply_bundle(&ten).unwrap();
    let mail = Target::app("mail");
    m.work(8 * MIN);
    m.wait(2 * MIN);
    assert_eq!(m.engine.desired_state().level_for(&mail), Level::Block);
    // Nobody was there: that time is given back.
    m.wait(MIN);
    assert_ne!(m.engine.desired_state().level_for(&mail), Level::Block);
    assert_eq!(m.budget("mail"), (480, 480));
    // Stopped a moment after the last input, it was use.
    m.touch();
    m.wait(20);
    assert_eq!(m.budget("mail"), (500, 480));
    let clock = m.clock.clone();
    let path = std::env::temp_dir().join(format!("clockblock-held-{}", uuid::Uuid::new_v4()));
    {
        let mut e = open(Store::open(&path).unwrap(), &clock);
        e.apply_bundle(&ten).unwrap();
        m.engine = e;
        m.touch();
        m.wait(20);
        assert_eq!(m.budget("mail"), (20, 0));
        m.engine = open(Store::in_memory().unwrap(), &clock);
    }
    let e = open(Store::open(&path).unwrap(), &clock);
    assert_eq!(e.status().budgets[0].used_secs, 20);
    drop(e);
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", path.display()));
    }
}

#[test]
fn time_that_is_not_sure_earns_nothing_yet() {
    let earning = format!(
        "{RULES}{}",
        r#"
  - id: reading
    type: earning
    spec: { targets: [ { app: books } ], budget: videos, every: 1m, gives: 1m, at_most: 30m }
"#
    );
    let mut m = Mac::new();
    // Looser: it waits for a day.
    m.engine.apply_bundle(&earning).unwrap();
    m.clock.advance(Duration::from_secs(24 * 3600));
    m.engine.tick().unwrap();
    m.touch();
    m.front = Target::app("books").into();
    m.work(MIN);
    m.wait(2 * MIN);
    let earned = |m: &Mac| m.engine.status().budgets[1].earned_secs;
    assert_eq!(earned(&m), 60);
    m.touch();
    assert_eq!(earned(&m), 180);
    m.wait(10 * MIN);
    assert_eq!(earned(&m), 180);
}

#[test]
fn budgets_and_screen_time_agree() {
    // Any day: worked, read, left, locked, slept and watched in any order.
    let mut seed = 7u64;
    let mut next = |n: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    for day in 0..12 {
        let mut m = Mac::new();
        m.windows = vec![browser_at(RIGHT, false)];
        let steps = 14;
        for _ in 0..steps {
            let secs = 1 + next(400);
            match next(6) {
                0 | 1 => m.work(secs),
                2 | 3 => {
                    m.wait(secs);
                    m.touch();
                }
                4 => {
                    m.hide(if next(2) == 0 { Locked } else { ScreenOff });
                    m.wait(secs % 90);
                    if next(2) == 0 {
                        m.sleep(secs * 10);
                    }
                    m.unhide();
                    m.touch();
                }
                _ => {
                    m.playing = vec![video(next(3) > 0, Some(RIGHT))];
                    m.report();
                    m.wait(secs);
                    m.playing.clear();
                    m.report();
                }
            }
        }
        m.touch();
        for (rule, what) in [("mail", "mail"), ("videos", "video.org")] {
            let (used, sure) = m.budget(rule);
            assert_eq!(used, sure, "day {day}");
            let seen = m.screen(what);
            // A tick is a second long, and counts whole or not at all.
            assert!(
                used.abs_diff(seen) <= steps,
                "day {day}, {what}: {used} {seen}"
            );
        }
    }
}
