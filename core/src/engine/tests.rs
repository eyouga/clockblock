use std::sync::Arc;
use std::time::Duration;

use clockblock_model::level::{FrictionKind, Level};
use clockblock_model::time::{FakeClock, UnixMillis};

use super::*;
use crate::store::ItemKind;

/// 2026-12-14 (Monday) 10:00 in Paris (UTC+1).
const START: i64 = 1_797_238_800_000;
const PARIS: i32 = 3600;
const MIN: Duration = Duration::from_secs(60);

const BUNDLE: &str = r#"
format: clockblock.bundle/v1
owner: { kind: personal }
categories:
  - id: social
    preset: clockblock/social@1
  - id: video
    matchers:
      - { kind: domain, pattern: youtube.com }
rules:
  - id: social-daily
    name: Social 30 min/day
    type: budget
    spec:
      targets: [ { category: social } ]
      limit: 30m
      levels: strict
  - id: no-video-mornings
    type: schedule
    spec:
      targets: [ { category: video } ]
      when: [ { start: "08:00", end: "12:00" } ]
"#;

struct T {
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn config() -> EngineConfig {
    EngineConfig {
        essentials: vec!["com.apple.finder".into(), "org.clockblock.helper".into()],
        ..EngineConfig::default()
    }
}

fn open(store: Store, clock: &Arc<FakeClock>) -> Engine {
    let c: Arc<dyn Clock> = clock.clone();
    Engine::open(store, c, Box::new(|_| PARIS), config()).unwrap()
}

impl T {
    fn new() -> Self {
        let clock = Arc::new(FakeClock::new(UnixMillis(START)));
        let engine = open(Store::in_memory().unwrap(), &clock);
        T { clock, engine }
    }

    fn with(bundle: &str) -> Self {
        let mut t = T::new();
        t.engine.apply_bundle(bundle).unwrap();
        t
    }

    /// Advances in 1 s ticks while `source` keeps reporting `targets`.
    fn spend(&mut self, d: Duration, kind: SourceKind, targets: &[Target]) {
        let report = ActivityReport {
            source: format!("{kind:?}"),
            kind,
            state: ActivityState::Active,
            targets: targets.iter().cloned().map(Shown::from).collect(),
            ..ActivityReport::default()
        };
        self.engine.report_activity(report.clone()).unwrap();
        for i in 0..d.as_secs() {
            self.clock.advance(Duration::from_secs(1));
            if i % 5 == 0 {
                self.engine.report_activity(report.clone()).unwrap();
            }
            self.engine.tick().unwrap();
        }
    }

    fn level(&self, t: &Target) -> Level {
        self.engine.desired_state().level_for(t)
    }
}

fn bsky() -> Target {
    Target::domain("bsky.app")
}

#[test]
fn budgets_count_usage_and_block_at_the_limit() {
    let mut t = T::with(BUNDLE);
    assert_eq!(t.level(&bsky()), Level::Allow);
    t.spend(23 * MIN, SourceKind::Browser, &[bsky()]);
    assert_eq!(t.level(&bsky()), Level::Allow);
    t.spend(MIN, SourceKind::Browser, &[bsky()]);
    assert_eq!(t.level(&bsky()), Level::Warn); // 24 min = 80 %
    // Other sites don't count.
    t.spend(10 * MIN, SourceKind::Browser, &[Target::domain("docs.rs")]);
    assert_eq!(t.engine.status().budgets[0].used_secs, 24 * 60);
    t.spend(
        6 * MIN,
        SourceKind::Browser,
        &[Target::domain("m.bsky.app")],
    );
    assert_eq!(t.level(&bsky()), Level::Block);
    assert_eq!(t.level(&Target::domain("www.reddit.com")), Level::Block);
    let e = t.engine.explain(&Target::domain("old.reddit.com"));
    assert_eq!(e.level, Level::Block);
    assert_eq!(e.because[0].rule, "social-daily");
    // Resets at 04:00 the next day.
    t.clock.advance(Duration::from_secs(18 * 3600));
    t.engine.tick().unwrap();
    assert_eq!(t.level(&bsky()), Level::Allow);
}

#[test]
fn afk_and_stale_sources_do_not_count() {
    let mut t = T::with(BUNDLE);
    t.engine
        .report_activity(ActivityReport {
            source: "mac".into(),
            kind: SourceKind::App,
            state: ActivityState::Afk,
            targets: vec![Target::app("com.hnc.Discord").into()],
            ..ActivityReport::default()
        })
        .unwrap();
    for _ in 0..120 {
        t.clock.advance(Duration::from_secs(1));
        t.engine.tick().unwrap();
    }
    t.engine
        .report_activity(ActivityReport {
            source: "mac".into(),
            kind: SourceKind::App,
            state: ActivityState::Active,
            targets: vec![Target::app("com.hnc.Discord").into()],
            ..ActivityReport::default()
        })
        .unwrap();
    // No heartbeat: only the source timeout (20 s) is charged.
    for _ in 0..120 {
        t.clock.advance(Duration::from_secs(1));
        t.engine.tick().unwrap();
    }
    assert_eq!(t.engine.status().budgets[0].used_secs, 20);
}

#[test]
fn schedules_follow_the_clock() {
    let mut t = T::with(BUNDLE);
    let yt = Target::domain("www.youtube.com");
    assert_eq!(t.level(&yt), Level::Block);
    let version = t.engine.desired_state().version;
    t.clock.advance(2 * 3600 * Duration::from_secs(1)); // 12:00
    assert!(t.engine.tick().unwrap().state_changed);
    assert_eq!(t.level(&yt), Level::Allow);
    assert!(t.engine.desired_state().version > version);
    assert!(!t.engine.tick().unwrap().state_changed);
}

#[test]
fn loosening_waits_and_tightening_does_not() {
    let mut t = T::with(BUNDLE);
    let looser = BUNDLE.replace("limit: 30m", "limit: 2h");
    let r = t.engine.apply_bundle(&looser).unwrap();
    assert!(r.applied.is_empty());
    assert_eq!(r.pending.len(), 1);
    assert_eq!(r.pending[0].effective_in_secs, 24 * 3600);
    assert_eq!(t.engine.status().budgets[0].limit_secs, 30 * 60);

    // Re-applying the same bundle keeps the original due time.
    t.clock.advance(Duration::from_secs(3600));
    let r = t.engine.apply_bundle(&looser).unwrap();
    assert_eq!(r.pending[0].effective_in_secs, 23 * 3600);

    // Applying the original again withdraws the request.
    let r = t.engine.apply_bundle(BUNDLE).unwrap();
    assert!(r.pending.is_empty());
    assert_eq!(r.withdrawn.len(), 1);

    // Tightening while a loosen waits: applied now, the request dropped.
    t.engine.apply_bundle(&looser).unwrap();
    let tighter = BUNDLE.replace("limit: 30m", "limit: 20m");
    let r = t.engine.apply_bundle(&tighter).unwrap();
    assert_eq!(r.applied.len(), 1);
    assert_eq!(r.applied[0].direction, Direction::Tighten);
    assert!(r.pending.is_empty());
    assert_eq!(t.engine.status().budgets[0].limit_secs, 20 * 60);

    // A loosen applies once due, with a notice.
    t.engine.apply_bundle(&looser).unwrap();
    t.clock.advance(Duration::from_secs(24 * 3600));
    let out = t.engine.tick().unwrap();
    assert!(matches!(&out.notices[..], [Notice::ChangeApplied { .. }]));
    assert_eq!(t.engine.status().budgets[0].limit_secs, 2 * 3600);
}

#[test]
fn removing_a_rule_or_adding_an_exception_is_a_loosen() {
    let mut t = T::with(BUNDLE);
    let without = BUNDLE.replace(
        "  - id: no-video-mornings",
        "  - id: no-video-mornings\n    enabled: false",
    );
    let r = t.engine.apply_bundle(&without).unwrap();
    assert_eq!(r.pending.len(), 1);
    assert!(
        r.pending[0]
            .summary
            .contains("disable rule no-video-mornings")
    );

    let with_exception = format!(
        "{BUNDLE}  - id: arte-ok\n    type: exception\n    spec:\n      targets: [ {{ domain: arte.tv }} ]\n"
    );
    let r = t.engine.apply_bundle(&with_exception).unwrap();
    // The disable request was withdrawn (the rule is back as it is now).
    assert_eq!(r.withdrawn.len(), 1);
    assert_eq!(r.pending.len(), 1);
    assert!(r.pending[0].summary.contains("add exception rule arte-ok"));
    // Cancelling it removes it.
    let id = r.pending[0].id;
    t.engine.cancel_pending(id).unwrap();
    assert!(t.engine.pending().unwrap().is_empty());
    assert!(t.engine.cancel_pending(id).is_err());
}

#[test]
fn adding_to_a_restricting_category_is_immediate() {
    let mut t = T::with(BUNDLE);
    let more = BUNDLE.replace(
        "      - { kind: domain, pattern: youtube.com }",
        "      - { kind: domain, pattern: youtube.com }\n      - { kind: domain, pattern: twitch.tv }",
    );
    let r = t.engine.apply_bundle(&more).unwrap();
    assert_eq!(r.applied.len(), 1);
    assert_eq!(t.level(&Target::domain("twitch.tv")), Level::Block);
    let r = t.engine.apply_bundle(BUNDLE).unwrap();
    assert_eq!(r.pending.len(), 1, "removing a matcher loosens");
}

const FOCUS: &str = r#"
format: clockblock.bundle/v1
rules:
  - id: deep-work
    type: focus
    spec:
      allow_only: [ { domain: docs.rs }, { app: com.microsoft.VSCode } ]
      when: [ { start: "09:00", end: "12:00" } ]
"#;

#[test]
fn focus_blocks_by_default_and_spares_essentials_and_connected_browsers() {
    let mut t = T::with(FOCUS);
    let s = t.engine.desired_state().clone();
    assert_eq!(s.default, Level::Block);
    assert_eq!(s.level_for(&Target::domain("docs.rs")), Level::Allow);
    assert_eq!(s.level_for(&Target::domain("bsky.app")), Level::Block);
    assert_eq!(
        s.level_for(&Target::app("com.microsoft.vscode")),
        Level::Allow
    );
    assert_eq!(s.level_for(&Target::app("com.apple.finder")), Level::Allow);
    // Without its extension, the browser is just another app.
    let zen = Target::app("app.zen-browser.zen");
    assert_eq!(s.level_for(&zen), Level::Block);
    t.spend(
        Duration::from_secs(2),
        SourceKind::Browser,
        &[Target::domain("docs.rs")],
    );
    assert_eq!(t.level(&zen), Level::Allow);
    // The extension goes silent: the browser is blocked again.
    for _ in 0..30 {
        t.clock.advance(Duration::from_secs(1));
        t.engine.tick().unwrap();
    }
    assert_eq!(t.level(&zen), Level::Block);
}

#[test]
fn the_status_tells_when_focus_begins_and_ends() {
    let t = T::with(FOCUS);
    let hours = |t: &T| t.engine.status().focus_changes_in_secs.map(|s| s / 3600);
    assert_eq!(hours(&t), Some(2), "10:00, until 12:00");
    t.clock.advance(MIN * 120);
    assert_eq!(hours(&t), Some(21), "until 9:00 tomorrow");
    let off = FOCUS.replace("type: focus", "type: focus\n    enabled: false");
    assert_eq!(hours(&T::with(&off)), None);
}

#[test]
fn bypass_needs_a_reason_and_expires() {
    let mut t = T::with(BUNDLE);
    let yt = Target::domain("youtube.com");
    assert!(matches!(
        t.engine.start_bypass("short", None, None),
        Err(EngineError::Bypass(_))
    ));
    let b = t
        .engine
        .start_bypass(
            "exam schedule is on youtube",
            Some(Duration::from_secs(10 * 3600)),
            Some(vec![yt.clone()]),
        )
        .unwrap();
    assert_eq!(b.left_secs, 3600, "capped at max_duration");
    let s = t.engine.desired_state();
    assert!(s.bypassed(&Target::domain("www.youtube.com")));
    assert!(!s.bypassed(&bsky()));
    assert_eq!(s.level_for(&yt), Level::Block, "rules still say block");
    t.clock.advance(Duration::from_secs(3600));
    let out = t.engine.tick().unwrap();
    assert!(out.notices.contains(&Notice::BypassEnded));
    assert!(!t.engine.desired_state().bypassed(&yt));
    let log = t.engine.audit_log(20).unwrap();
    assert!(log.iter().any(|(_, k, _)| k == "bypass_started"));
    assert!(log.iter().any(|(_, k, _)| k == "bypass_expired"));
}

#[test]
fn test_blocks_only_add_strictness_and_end_on_their_own() {
    let mut t = T::with(BUNDLE);
    let chrome = Target::app("com.android.chrome");
    let yt = Target::domain("youtube.com");
    assert!(matches!(
        t.engine.start_test(vec![], Level::Block, None),
        Err(EngineError::Test(_))
    ));
    assert!(matches!(
        t.engine
            .start_test(vec![chrome.clone()], Level::Allow, None),
        Err(EngineError::Test(_))
    ));
    let pause = Level::Friction(FrictionKind::Delay {
        delay: Duration::from_secs(10),
    });
    let before = t.engine.desired_state().version;
    let info = t
        .engine
        .start_test(
            vec![chrome.clone(), Target::domain("Example.COM"), yt.clone()],
            pause.clone(),
            Some(Duration::from_secs(3600)),
        )
        .unwrap();
    assert_eq!(info.left_secs, 600, "capped at TEST_MAX");
    assert!(t.engine.desired_state().version > before);
    assert_eq!(t.level(&Target::app("com.android.Chrome")), pause);
    assert_eq!(t.level(&Target::domain("www.example.com")), pause);
    assert_eq!(t.level(&yt), Level::Block, "a test never loosens a rule");
    assert_eq!(t.level(&bsky()), Level::Allow);
    let e = t.engine.explain(&chrome);
    assert!(e.test.is_some());
    assert_eq!(e.level, pause, "the explanation shows what is enforced");
    assert_eq!(t.engine.explain(&yt).level, Level::Block);
    assert!(t.engine.explain(&bsky()).test.is_none());
    assert!(t.engine.status().test.is_some());
    // The bypass lifts a test like a rule, so it can be tried too.
    t.engine
        .start_bypass(
            "checking the bypass works",
            None,
            Some(vec![chrome.clone()]),
        )
        .unwrap();
    assert!(t.engine.desired_state().bypassed(&chrome));
    t.engine.end_bypass().unwrap();

    t.clock.advance(Duration::from_secs(600));
    let out = t.engine.tick().unwrap();
    assert!(out.notices.contains(&Notice::TestEnded));
    assert!(out.state_changed);
    assert_eq!(t.level(&chrome), Level::Allow);
    assert_eq!(t.level(&yt), Level::Block);
    assert!(t.engine.status().test.is_none());

    assert!(!t.engine.end_test().unwrap());
    t.engine
        .start_test(vec![chrome.clone()], Level::Block, None)
        .unwrap();
    assert_eq!(t.engine.status().test.unwrap().left_secs, 120);
    assert_eq!(t.level(&chrome), Level::Block);
    assert!(t.engine.end_test().unwrap());
    assert_eq!(t.level(&chrome), Level::Allow);
    let log = t.engine.audit_log(30).unwrap();
    assert_eq!(
        log.iter().filter(|(_, k, _)| k == "test_started").count(),
        2
    );
    assert_eq!(log.iter().filter(|(_, k, _)| k == "test_ended").count(), 2);
}

#[test]
fn budget_notices_fire_once_per_step() {
    let mut t = T::with(BUNDLE);
    let mut notices = Vec::new();
    let report = ActivityReport {
        source: "zen".into(),
        kind: SourceKind::Browser,
        state: ActivityState::Active,
        targets: vec![bsky().into()],
        ..ActivityReport::default()
    };
    for _ in 0..(31 * 60) {
        t.clock.advance(Duration::from_secs(1));
        t.engine.report_activity(report.clone()).unwrap();
        notices.extend(t.engine.tick().unwrap().notices);
    }
    let levels: Vec<Level> = notices
        .iter()
        .filter_map(|n| match n {
            Notice::Budget { level, .. } => Some(level.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(levels, [Level::Warn, Level::Block]);
}

#[test]
fn state_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("clockblock-test-{}", LineageId::random().0));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("core.sqlite");
    let clock = Arc::new(FakeClock::new(UnixMillis(START)));
    let (epoch, version) = {
        let mut t = T {
            engine: open(Store::open(&path).unwrap(), &clock),
            clock: clock.clone(),
        };
        t.engine.apply_bundle(BUNDLE).unwrap();
        t.engine
            .apply_bundle(&BUNDLE.replace("limit: 30m", "limit: 1h"))
            .unwrap();
        t.spend(5 * MIN, SourceKind::Browser, &[bsky()]);
        let s = t.engine.desired_state();
        (s.epoch, s.version)
    }; // dropped: usage flushed
    let e = open(Store::open(&path).unwrap(), &clock);
    assert_eq!(e.desired_state().epoch, epoch);
    assert!(e.desired_state().version > version);
    assert_eq!(e.status().budgets[0].used_secs, 5 * 60);
    assert_eq!(e.pending().unwrap().len(), 1);
    assert_eq!(
        e.desired_state().level_for(&Target::domain("youtube.com")),
        Level::Block
    );
    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn export_round_trips() {
    let mut t = T::with(BUNDLE);
    let exported = t.engine.export_bundle();
    let r = t.engine.apply_bundle(&exported).unwrap();
    assert!(r.applied.is_empty() && r.pending.is_empty(), "{r:?}");
    assert!(exported.contains("template: clockblock/social@1"));
    assert!(!exported.contains("preset:"));
    assert!(exported.contains("instagram.com"), "templates are copied");
    assert!(!exported.contains('!'), "no YAML tags: {exported}");
}

#[test]
fn bad_bundles_change_nothing() {
    let mut t = T::with(BUNDLE);
    let v = t.engine.desired_state().version;
    for bad in [
        BUNDLE.replace("limit: 30m", "limit: soon"),
        BUNDLE.replace("clockblock/social@1", "clockblock/social@7"),
        BUNDLE.replace("{ category: video }", "{ category: games }"),
        "format: clockblock.bundle/v2\n".to_owned(),
    ] {
        assert!(
            matches!(t.engine.apply_bundle(&bad), Err(EngineError::Bundle(_))),
            "{bad}"
        );
    }
    assert_eq!(t.engine.desired_state().version, v);
    let err = t
        .engine
        .apply_bundle(&BUNDLE.replace("limit: 30m", "limt: 30m"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("rules[0]") && err.contains("limt"), "{err}");
    // Friction levels parse in YAML too.
    let friction = BUNDLE.replace(
        "      when: [ { start: \"08:00\", end: \"12:00\" } ]",
        "      when: [ { start: \"08:00\", end: \"12:00\" } ]\n      level: { friction: { kind: delay, ms: 30000 } }",
    );
    t.engine.apply_bundle(&friction).unwrap();
    assert!(t.engine.pending().unwrap()[0].summary.contains("loosen"));
    let _ = FrictionKind::Confirm;
}

#[test]
fn history_keeps_every_version() {
    let mut t = T::with(BUNDLE);
    t.engine
        .apply_bundle(&BUNDLE.replace("limit: 30m", "limit: 20m"))
        .unwrap();
    t.engine
        .apply_bundle(&BUNDLE.replace("limit: 30m", "limit: 2h"))
        .unwrap();
    t.clock.advance(Duration::from_secs(24 * 3600));
    t.engine.tick().unwrap();

    let h = t
        .engine
        .history(Some((ItemKind::Rule, "social-daily")), 10)
        .unwrap();
    let limits: Vec<(String, String, bool)> = h
        .iter()
        .map(|e| {
            (
                e.old["spec"]["limit"].as_str().unwrap_or("-").to_owned(),
                e.new["spec"]["limit"].as_str().unwrap_or("-").to_owned(),
                e.delayed,
            )
        })
        .collect();
    assert_eq!(
        limits,
        [
            ("20m".to_owned(), "2h".to_owned(), true),
            ("30m".to_owned(), "20m".to_owned(), false),
            ("-".to_owned(), "30m".to_owned(), false),
        ]
    );
    assert_eq!(h[0].direction, Direction::Loosen);
    assert_eq!(h[1].direction, Direction::Tighten);
    assert!(t.engine.history(None, 100).unwrap().len() >= 5);
}

#[test]
fn preview_matches_apply_and_changes_nothing() {
    let mut t = T::with(BUNDLE);
    let next = BUNDLE
        .replace("limit: 30m", "limit: 2h")
        .replace("\"08:00\", end: \"12:00\"", "\"07:00\", end: \"12:00\"");
    let version = t.engine.desired_state().version;
    let history = t.engine.history(None, 100).unwrap().len();
    let preview = t.engine.preview_bundle(&next).unwrap();
    assert_eq!(t.engine.desired_state().version, version);
    assert_eq!(t.engine.history(None, 100).unwrap().len(), history);
    assert!(t.engine.pending().unwrap().is_empty());
    assert_eq!(preview.applied.len(), 1); // wider schedule: now
    assert_eq!(preview.pending.len(), 1); // higher limit: waits

    let real = t.engine.apply_bundle(&next).unwrap();
    assert_eq!(real.applied, preview.applied);
    assert_eq!(real.pending.len(), 1);
    assert_eq!(real.pending[0].summary, preview.pending[0].summary);
    assert_eq!(
        real.pending[0].effective_ms,
        preview.pending[0].effective_ms
    );
    assert!(t.engine.bundle_value()["rules"].as_array().unwrap().len() == 2);
}

#[test]
fn screen_time_by_app_site_and_category() {
    let mut t = T::with(BUNDLE);
    t.clock.advance(Duration::from_secs(3 * 3600)); // 13:00, after the video schedule
    let terminal = Target::app("com.apple.Terminal");
    let youtube = Target::domain("www.youtube.com");
    t.spend(3 * MIN, SourceKind::App, std::slice::from_ref(&terminal));
    t.spend(2 * MIN, SourceKind::Browser, std::slice::from_ref(&youtube));

    let today = t.engine.today();
    let st = t.engine.screen_time(today - 6, today, Whose::This).unwrap();
    assert_eq!(st.days.len(), 7);
    assert_eq!(st.days[6].date, "2026-12-14");
    assert_eq!(st.days[6].secs, st.total_secs);
    // The app source stays alive up to 20 s after its last report.
    assert_eq!(st.apps[0].target, terminal);
    assert!(
        (180..=200).contains(&st.apps[0].secs),
        "{}",
        st.apps[0].secs
    );
    assert_eq!(st.domains[0].target, youtube);
    assert_eq!(st.domains[0].secs, 120);
    assert_eq!(st.domains[0].categories, ["video"]);
    // Overlapping sources count once in the total.
    assert_eq!(st.total_secs, 300);
    assert_eq!(st.hours[13], 300);
    assert_eq!(st.categories.len(), 1);
    assert_eq!(
        (st.categories[0].id.as_str(), st.categories[0].secs),
        ("video", 120)
    );

    // Other days are empty.
    let yesterday = t
        .engine
        .screen_time(today - 1, today - 1, Whose::This)
        .unwrap();
    assert_eq!(yesterday.total_secs, 0);
}

#[test]
fn desired_bundle_keeps_waiting_changes() {
    let mut t = T::with(BUNDLE);
    let looser = BUNDLE
        .replace("limit: 30m", "limit: 2h")
        .replace("\"08:00\", end: \"12:00\"", "\"09:00\", end: \"12:00\"");
    t.engine.apply_bundle(&looser).unwrap();
    let pending = t.engine.pending().unwrap();
    assert_eq!(pending.len(), 2);

    let desired = t.engine.desired_bundle_value().unwrap();
    assert_eq!(desired["rules"][0]["spec"]["limit"], "2h");
    assert_eq!(t.engine.bundle_value()["rules"][0]["spec"]["limit"], "30m");

    // An editor saving the desired bundle (here unchanged) keeps both.
    t.clock.advance(Duration::from_secs(3600));
    let report = t.engine.apply_bundle(&desired.to_string()).unwrap();
    assert!(report.applied.is_empty() && report.withdrawn.is_empty());
    assert_eq!(
        report.pending,
        pending
            .iter()
            .map(|p| PendingInfo {
                effective_in_secs: p.effective_in_secs - 3600,
                ..p.clone()
            })
            .collect::<Vec<_>>()
    );
}

const NESTED: &str = r#"
format: clockblock.bundle/v1
categories:
  - id: instagram
    matchers:
      - { kind: domain, pattern: instagram.com }
      - { kind: app_id, pattern: com.instagram.android }
  - id: feed
    includes: [ instagram ]
    excludes:
      - { kind: domain, pattern: instagram.com/direct }
  - id: messages
    matchers:
      - { kind: domain, pattern: instagram.com/direct }
  - id: social
    includes: [ feed ]
    matchers:
      - { kind: domain, pattern: x.com }
rules:
  - id: social-daily
    type: budget
    spec:
      targets: [ { category: social } ]
      limit: 10m
      levels: strict
"#;

#[test]
fn included_categories_count_and_their_changes_have_directions() {
    let mut t = T::with(NESTED);
    let app = Target::app("com.instagram.android");
    t.spend(4 * MIN, SourceKind::App, std::slice::from_ref(&app));
    assert_eq!(t.engine.status().budgets[0].used_secs, 4 * 60);
    // Messages are left out of the feed, so they do not count.
    let dm = Target::domain("www.instagram.com/direct/t/123");
    t.spend(3 * MIN, SourceKind::Browser, &[dm]);
    assert!(t.engine.status().budgets[0].used_secs < 5 * 60);
    t.spend(7 * MIN, SourceKind::Browser, &[Target::domain("x.com")]);
    assert_eq!(t.level(&app), Level::Block);
    assert_eq!(
        t.level(&Target::domain("www.instagram.com/reels/1")),
        Level::Block
    );
    assert_eq!(
        t.level(&Target::domain("www.instagram.com/direct/t/1")),
        Level::Allow
    );
    assert_eq!(
        t.engine.explain(&Target::domain("instagram.com")).level,
        Level::Block
    );

    // Removing from an included category shrinks the budgeted one: a loosen.
    let fewer = NESTED.replace(
        "      - { kind: app_id, pattern: com.instagram.android }\n",
        "",
    );
    let r = t.engine.apply_bundle(&fewer).unwrap();
    assert!(r.applied.is_empty() && r.pending.len() == 1, "{r:?}");
    assert_eq!(t.level(&app), Level::Block);
    // Growing it applies at once.
    let more = NESTED.replace(
        "      - { kind: domain, pattern: instagram.com }\n",
        "      - { kind: domain, pattern: instagram.com }\n      - { kind: domain, pattern: threads.net }\n",
    );
    let r = t.engine.apply_bundle(&more).unwrap();
    assert_eq!(r.applied.len(), 1, "{r:?}");
    assert_eq!(t.level(&Target::domain("threads.net")), Level::Block);
    // Leaving more out of the feed loosens too.
    let excluded = more.replace(
        "    excludes:\n",
        "    excludes:\n      - { kind: domain, pattern: instagram.com/reels }\n",
    );
    let r = t.engine.apply_bundle(&excluded).unwrap();
    // (Applying `more` replaced the waiting removal of the app.)
    assert!(r.applied.is_empty(), "{r:?}");
    assert_eq!(r.pending.len(), 1, "{r:?}");
    assert_eq!(r.pending[0].item, "category feed");

    let looped = NESTED.replace("includes: [ instagram ]", "includes: [ instagram, social ]");
    assert!(
        matches!(t.engine.apply_bundle(&looped), Err(EngineError::Bundle(e)) if e.contains("feed → social → feed")),
    );
}

#[test]
fn sections_are_told_apart_and_reported_without_the_page() {
    let mut t = T::with(NESTED);
    let state = t.engine.desired_state();
    assert_eq!(state.sections, ["instagram.com/direct"]);
    // The section needs no entry while nothing limits the site.
    assert!(state.entries.is_empty(), "{:?}", state.entries);
    t.spend(
        2 * MIN,
        SourceKind::Browser,
        &[Target::domain("https://www.instagram.com/direct/t/123?x=1")],
    );
    t.spend(
        MIN,
        SourceKind::Browser,
        &[Target::domain("www.instagram.com/reels/abc")],
    );
    let today = t.engine.today();
    let st = t.engine.screen_time(today, today, Whose::This).unwrap();
    let sites: Vec<(&Target, u64)> = st.domains.iter().map(|d| (&d.target, d.secs)).collect();
    assert_eq!(
        sites,
        [
            (&Target::domain("www.instagram.com/direct"), 120),
            (&Target::domain("www.instagram.com"), 60)
        ]
    );
    assert_eq!(st.domains[1].categories, ["feed", "instagram", "social"]);
    assert_eq!(st.domains[0].categories, ["instagram", "messages"]);
}

/// Reels, but for what friends send, get 10 minutes; Instagram two hours.
const PARTS: &str = r#"
format: clockblock.bundle/v1
categories:
  - id: reels
    name: Reels
    matchers:
      - { kind: app_id, pattern: com.instagram.android/reels }
      - { kind: domain, pattern: instagram.com/reels }
    excludes:
      - { kind: app_id, pattern: com.instagram.android/reels/from-friends }
rules:
  - id: reels
    type: budget
    spec: { targets: [ { category: reels } ], limit: 10m, levels: strict }
  - id: instagram
    type: budget
    spec: { targets: [ { app: com.instagram.android } ], limit: 2h, levels: strict }
"#;

#[test]
fn parts_of_an_app_have_their_own_rules() {
    let mut t = T::with(PARTS);
    let app = Target::app("com.instagram.android");
    let reels = Target::app("com.instagram.android/reels");
    let friends = Target::app("com.instagram.android/reels/from-friends");
    let state = t.engine.desired_state();
    assert_eq!(
        state.app_sections,
        [
            "com.instagram.android/reels",
            "com.instagram.android/reels/from-friends"
        ]
    );
    assert_eq!(state.sections, ["instagram.com/reels"]);

    // What friends send counts for the app, not for Reels.
    t.spend(8 * MIN, SourceKind::App, std::slice::from_ref(&friends));
    t.spend(10 * MIN, SourceKind::App, std::slice::from_ref(&reels));
    let used: Vec<u64> = (t.engine.status().budgets.iter())
        .map(|b| b.used_secs)
        .collect();
    assert_eq!(used, [600, 18 * 60]);
    assert_eq!(t.level(&reels), Level::Block);
    assert_eq!(t.level(&friends), Level::Allow);
    assert_eq!(t.level(&app), Level::Allow);

    // Used up as a whole, no part of it is left.
    t.spend(102 * MIN, SourceKind::App, std::slice::from_ref(&app));
    for x in [&app, &reels, &friends] {
        assert_eq!(t.level(x), Level::Block, "{x:?}");
    }
}

#[test]
fn only_parts_that_a_rule_names_are_recorded() {
    let mut t = T::with(PARTS);
    for seen in ["reels/AbC", "stories", "reels/from-friends/42"] {
        let seen = Target::app(format!("com.instagram.android/{seen}"));
        t.spend(MIN, SourceKind::App, &[seen]);
    }
    let today = t.engine.today();
    let st = t.engine.screen_time(today, today, Whose::This).unwrap();
    let mut apps: Vec<(&Target, u64)> = st.apps.iter().map(|a| (&a.target, a.secs)).collect();
    apps.sort();
    assert_eq!(
        apps,
        [
            (&Target::app("com.instagram.android"), 60),
            (&Target::app("com.instagram.android/reels"), 60),
            (&Target::app("com.instagram.android/reels/from-friends"), 60),
        ]
    );
}

#[test]
fn bypasses_and_tests_cover_the_parts_of_an_app() {
    let mut t = T::with(PARTS);
    let app = Target::app("com.instagram.android");
    let reels = Target::app("com.instagram.android/reels");
    t.spend(10 * MIN, SourceKind::App, std::slice::from_ref(&reels));
    t.engine
        .start_bypass("a friend is waiting", None, Some(vec![app.clone()]))
        .unwrap();
    assert!(t.engine.desired_state().bypassed(&reels));
    t.engine.end_bypass().unwrap();
    t.engine
        .start_test(vec![app.clone()], Level::Block, None)
        .unwrap();
    let friends = Target::app("com.instagram.android/reels/from-friends");
    assert_eq!(t.level(&friends), Level::Block);
}

#[test]
fn an_allowed_subdomain_keeps_its_entry() {
    let mut t = T::with(
        r#"
format: clockblock.bundle/v1
rules:
  - id: no-video
    type: schedule
    spec:
      targets: [ { domain: youtube.com } ]
      when: [ { start: "00:00", end: "00:00" } ]
  - id: music
    type: exception
    spec:
      targets: [ { domain: music.youtube.com }, { domain: youtube.com/feed/subscriptions } ]
"#,
    );
    // Exceptions loosen: they wait a day.
    t.clock.advance(Duration::from_secs(25 * 3600));
    t.engine.tick().unwrap();
    assert_eq!(t.level(&Target::domain("www.youtube.com")), Level::Block);
    assert_eq!(t.level(&Target::domain("music.youtube.com")), Level::Allow);
    assert_eq!(
        t.level(&Target::domain("youtube.com/feed/subscriptions/x")),
        Level::Allow
    );
    assert_eq!(
        t.level(&Target::domain("youtube.com/feed/trending")),
        Level::Block
    );
}

#[test]
fn stored_presets_become_copies_on_open() {
    let clock = Arc::new(FakeClock::new(UnixMillis(START)));
    let store = Store::in_memory().unwrap();
    store
        .put_category("social", r#"{"id":"social","preset":"clockblock/social@1","matchers":[{"kind":"domain","pattern":"lobste.rs"}]}"#)
        .unwrap();
    let e = open(store, &clock);
    let social = &e.bundle_value()["categories"][0];
    assert_eq!(social["template"], "clockblock/social@1");
    assert!(social.get("preset").is_none());
    assert_eq!(social["name"], "Social");
    let n = social["matchers"].as_array().unwrap().len();
    assert_eq!(
        n,
        presets::get("clockblock/social@1").unwrap().matchers.len() + 1
    );
    assert!(
        e.audit_log(10)
            .unwrap()
            .iter()
            .any(|(_, kind, _)| kind == "category_converted")
    );
}

#[test]
fn a_budget_per_hour_starts_over_every_hour() {
    let mut t = T::with(&BUNDLE.replace("limit: 30m", "limit: 10m\n      window: hour"));
    let site = [Target::domain("bsky.app")];
    let used = |t: &T| {
        let b = &t.engine.status().budgets[0];
        (b.used_secs / 60, b.resets_in_secs / 60)
    };
    t.spend(MIN * 10, SourceKind::Browser, &site);
    assert_eq!(used(&t), (10, 50));
    let at = |t: &T| t.engine.explain(&site[0]).level;
    assert_eq!(at(&t), Level::Block);

    // Kept over a restart, and gone with the hour.
    t.engine.flush().unwrap();
    let store = std::mem::replace(&mut t.engine.store, Store::in_memory().unwrap());
    t.engine = open(store, &t.clock);
    assert_eq!(used(&t).0, 10);
    t.clock.advance(MIN * 50);
    t.engine.tick().unwrap();
    assert_eq!(used(&t), (0, 60));
    assert_eq!(at(&t), Level::Allow);

    // Days later the hours are deleted.
    t.spend(MIN, SourceKind::Browser, &site);
    t.engine.flush().unwrap();
    let rows = |t: &T| t.engine.store.usage(i32::MIN).unwrap().len();
    assert_eq!(rows(&t), 2);
    t.clock.advance(MIN * 60 * 24 * 10);
    t.engine.load_usage(t.engine.now()).unwrap();
    assert_eq!(rows(&t), 0);

    // An hour an hour is no limit.
    let none = BUNDLE.replace("limit: 30m", "limit: 1h\n      window: hour");
    assert!(T::new().engine.apply_bundle(&none).is_err());
}

#[test]
#[cfg_attr(
    not(any(debug_assertions, feature = "dev-mode")),
    ignore = "this build has no dev mode"
)]
fn dev_mode_applies_at_once_and_resets_usage() {
    let mut t = T::with(BUNDLE);
    let looser = BUNDLE.replace("limit: 30m", "limit: 2h");
    // Off: a loosen waits, and the tools refuse.
    let r = t.engine.apply_bundle(&looser).unwrap();
    let id = r.pending[0].id;
    assert!(matches!(
        t.engine.apply_pending_now(id),
        Err(EngineError::Dev(_))
    ));
    assert!(matches!(
        t.engine.reset_usage(None),
        Err(EngineError::Dev(_))
    ));

    t.engine.set_dev_mode(true).unwrap();
    assert!(t.engine.status().dev_mode);
    // A waiting change applies on request.
    t.engine.apply_pending_now(id).unwrap();
    assert!(t.engine.pending().unwrap().is_empty());
    assert_eq!(t.engine.status().budgets[0].limit_secs, 2 * 3600);
    // Loosening applies at once, deleting a rule too.
    let r = t
        .engine
        .apply_bundle(BUNDLE.replace("limit: 30m", "limit: 3h").as_str())
        .unwrap();
    assert_eq!(r.applied.len(), 1);
    assert!(r.pending.is_empty());
    let r = t.engine.apply_bundle(BUNDLE).unwrap();
    assert_eq!(r.applied[0].direction, Direction::Tighten);

    // Usage goes back to zero for the current day; screen time stays.
    t.spend(31 * MIN, SourceKind::Browser, &[bsky()]);
    assert_eq!(t.level(&bsky()), Level::Block);
    assert_eq!(t.engine.reset_usage(None).unwrap(), vec!["social-daily"]);
    assert_eq!(t.level(&bsky()), Level::Allow);
    assert_eq!(t.engine.status().budgets[0].used_secs, 0);
    let today = t.engine.today();
    assert!(
        t.engine
            .screen_time(today, today, Whose::This)
            .unwrap()
            .total_secs
            >= 31 * 60
    );
    assert!(matches!(
        t.engine.reset_usage(Some("no-video-mornings")),
        Err(EngineError::NotFound(_))
    ));

    // Test blocks may last longer.
    let info = t
        .engine
        .start_test(
            vec![bsky()],
            Level::Block,
            Some(Duration::from_secs(3 * 3600)),
        )
        .unwrap();
    assert_eq!(info.left_secs, 3 * 3600);

    // It survives a restart, and turning it off is logged too.
    let store = std::mem::replace(&mut t.engine.store, Store::in_memory().unwrap());
    let mut e = open(store, &t.clock);
    assert!(e.dev_mode());
    assert_eq!(e.status().budgets[0].used_secs, 0, "so does the reset");
    e.set_dev_mode(false).unwrap();
    let log = e.audit_log(50).unwrap();
    assert!(log.iter().any(|(_, k, _)| k == "dev_mode_on"));
    assert!(log.iter().any(|(_, k, _)| k == "dev_mode_off"));
    assert!(log.iter().any(|(_, k, _)| k == "usage_reset"));
    let r = e.apply_bundle(&looser).unwrap();
    assert_eq!(r.pending.len(), 1);
}

/// Release builds without the `dev-mode` feature: no way to turn it on, and
/// a switch left on by an earlier dev build does nothing. Runs with
/// `cargo test --release -p clockblock-core dev_mode`.
#[test]
#[cfg_attr(
    any(debug_assertions, feature = "dev-mode"),
    ignore = "release builds without the dev-mode feature only"
)]
fn release_builds_have_no_dev_mode() {
    let mut t = T::with(BUNDLE);
    assert!(matches!(
        t.engine.set_dev_mode(true),
        Err(EngineError::Dev(_))
    ));
    let store = std::mem::replace(&mut t.engine.store, Store::in_memory().unwrap());
    store.set_meta("dev_mode", "1").unwrap();
    let mut e = open(store, &t.clock);
    assert!(!e.dev_mode() && !e.status().dev_mode);
    let r = e
        .apply_bundle(BUNDLE.replace("limit: 30m", "limit: 2h").as_str())
        .unwrap();
    assert_eq!(r.pending.len(), 1);
    assert!(matches!(
        e.apply_pending_now(r.pending[0].id),
        Err(EngineError::Dev(_))
    ));
    assert!(matches!(e.reset_usage(None), Err(EngineError::Dev(_))));
}

/// 10 minutes in Anki give 5 minutes on the budget (ADR 0046).
#[test]
fn useful_time_opens_a_used_up_budget_again() {
    const EARN: &str = "
  - id: anki
    name: Anki
    type: earning
    spec: { budget: social-daily, targets: [ { app: net.ankiweb.dtop } ], every: 10m, gives: 5m, at_most: 10m }
";
    let mut t = T::new();
    let bundle = format!("{}{EARN}", BUNDLE.trim_end());
    t.engine.apply_bundle(BUNDLE).unwrap();
    // Earning is looser: it waits like any other looser rule.
    let r = t.engine.apply_bundle(&bundle).unwrap();
    assert_eq!((r.applied.len(), r.pending.len()), (0, 1));
    t.clock.advance(Duration::from_secs(24 * 3600));
    t.engine.tick().unwrap();
    let anki = Target::app("net.ankiweb.dtop");
    t.spend(30 * MIN, SourceKind::Browser, &[bsky()]);
    assert_eq!(t.level(&bsky()), Level::Block);
    t.engine
        .report_activity(ActivityReport {
            source: "Browser".into(),
            kind: SourceKind::Browser,
            state: ActivityState::Active,
            targets: vec![],
            ..ActivityReport::default()
        })
        .unwrap();

    t.spend(9 * MIN, SourceKind::App, std::slice::from_ref(&anki));
    let b = t.engine.status().budgets[0].clone();
    assert_eq!((b.limit_secs, b.earned_secs), (30 * 60, 0));
    assert_eq!(b.earning[0].done, 9 * 60);
    assert!(b.earning[0].counting);
    assert_eq!(t.level(&bsky()), Level::Block);

    let mut notices = Vec::new();
    let report = |t: &mut T| {
        t.engine
            .report_activity(ActivityReport {
                source: "App".into(),
                kind: SourceKind::App,
                state: ActivityState::Active,
                targets: vec![anki.clone().into()],
                ..ActivityReport::default()
            })
            .unwrap();
    };
    for _ in 0..2 * 60 {
        t.clock.advance(Duration::from_secs(1));
        report(&mut t);
        notices.extend(t.engine.tick().unwrap().notices);
    }
    assert_eq!(
        notices,
        [Notice::Earned {
            rule: "anki".into(),
            name: "Anki".into(),
            budget: "Social 30 min/day".into(),
            earned_secs: 300,
            left_secs: Some(300),
            full: false,
        }]
    );
    assert_eq!(t.level(&bsky()), Level::Warn);
    let e = t.engine.explain(&bsky());
    let detail = json(&e.rules[0].detail);
    assert!(
        detail.contains(r#""limit":"35m""#) && detail.contains(r#""earned":"5m""#),
        "{detail}"
    );

    // No more than the most a day; the next day starts without it.
    t.spend(60 * MIN, SourceKind::App, std::slice::from_ref(&anki));
    let b = t.engine.status().budgets[0].clone();
    assert_eq!((b.limit_secs, b.left_secs), (40 * 60, Some(600)));
    t.clock.advance(Duration::from_secs(24 * 3600));
    t.engine.tick().unwrap();
    let b = t.engine.status().budgets[0].clone();
    assert_eq!((b.limit_secs, b.earned_secs), (30 * 60, 0));
}

const CARDS: &str = "
  - id: anki
    name: Anki
    type: earning
    spec: { budget: social-daily, results: { source: anki, unit: cards }, every: 20, gives: 5m, at_most: 10m }
";

fn ids(from: u32, to: u32) -> Vec<String> {
    (from..to).map(|n| format!("r{n}")).collect()
}

#[test]
fn kept_time_is_there_the_next_day() {
    const EARN: &str = "
  - id: anki
    type: earning
    spec: { budget: social-daily, targets: [ { app: net.ankiweb.dtop } ], every: 10m, gives: 5m, at_most: 10m, keep: 1h }
";
    let mut t = T::with(&format!("{}{EARN}", BUNDLE.trim_end()));
    let day = Duration::from_secs(24 * 3600);
    t.clock.advance(day);
    t.engine.tick().unwrap();
    t.spend(
        30 * MIN,
        SourceKind::App,
        &[Target::app("net.ankiweb.dtop")],
    );
    let now = |t: &T| {
        let b = t.engine.status().budgets[0].clone();
        let e = b.earning[0].clone();
        assert_eq!((e.keep_secs, b.used_secs), (Some(3600), 0));
        let m = [b.limit_secs, b.earned_secs, e.earned_secs, e.kept_secs];
        (m.map(|s| s / 60), e.later_secs / 60)
    };
    assert_eq!(now(&t), ([40, 10, 10, 0], 10));
    t.clock.advance(day);
    t.engine.tick().unwrap();
    assert_eq!(now(&t), ([40, 10, 0, 10], 10));
    // Also after a restart ten days on.
    t.engine.flush().unwrap();
    t.clock.advance(day * 10);
    let store = std::mem::replace(&mut t.engine.store, Store::in_memory().unwrap());
    t.engine = open(store, &t.clock);
    assert_eq!(now(&t), ([40, 10, 0, 10], 10));
}

/// 20 cards give 5 minutes, once the user let Anki report (ADR 0046).
#[test]
fn results_of_an_approved_app_earn_time() {
    let mut t = T::with(&format!("{}{CARDS}", BUNDLE.trim_end()));
    let token = t.engine.progress_ask("anki", "Anki", "Cards").unwrap();
    let report =
        |t: &mut T, token: &str, ids: &[String]| t.engine.progress_report("anki", token, ids);
    // Not approved: nothing counts, and nothing is lost.
    let r = report(&mut t, &token, &ids(0, 5)).unwrap();
    assert_eq!((r.approved, r.counted), (false, 0));
    assert!(report(&mut t, "cbp_other", &ids(0, 5)).is_err());
    assert!(t.engine.progress_report("duolingo", &token, &[]).is_err());

    // Approving waits, as the rule itself does.
    let a = t.engine.progress_approve("anki").unwrap();
    assert_eq!(a.counts_from_ms, Some(START + 24 * 3_600_000));
    let r = report(&mut t, &token, &ids(0, 5)).unwrap();
    assert_eq!((r.approved, r.counted), (true, 0));
    // Asking again would take over its name.
    assert!(t.engine.progress_ask("anki", "Anki", "cards").is_err());
    t.clock.advance(Duration::from_secs(24 * 3600));
    t.engine.tick().unwrap();

    let r = report(&mut t, &token, &ids(0, 14)).unwrap();
    assert_eq!(r.counted, 14);
    assert_eq!(
        r.toward,
        [Toward {
            done: 14,
            every: 20,
            full: false
        }]
    );
    // Sent twice, counted once.
    assert_eq!(report(&mut t, &token, &ids(0, 14)).unwrap().counted, 0);
    assert!(t.engine.tick().unwrap().notices.is_empty());
    let e = t.engine.status().budgets[0].earning[0].clone();
    assert_eq!((e.done, e.every, e.earned_secs), (14, 20, 0));
    assert_eq!(e.unit.as_deref(), Some("cards"));

    assert_eq!(report(&mut t, &token, &ids(10, 25)).unwrap().counted, 11);
    let notices = t.engine.tick().unwrap().notices;
    let [
        Notice::Earned {
            earned_secs: 300,
            left_secs: Some(left),
            full: false,
            ..
        },
    ] = notices[..]
    else {
        panic!("{notices:?}")
    };
    assert_eq!(left, 35 * 60);
    // 40 cards are the most that earn anything.
    let r = report(&mut t, &token, &ids(25, 200)).unwrap();
    assert!(r.toward[0].full);
    let notices = t.engine.tick().unwrap().notices;
    assert!(matches!(notices[..], [Notice::Earned { full: true, .. }]));
    assert_eq!(t.engine.status().budgets[0].limit_secs, 40 * 60);

    // Removed: its token is worth nothing, what it earned stays, and coming
    // back doesn't count the same results again.
    t.engine.progress_remove("anki").unwrap();
    assert!(report(&mut t, &token, &ids(300, 301)).is_err());
    assert_eq!(t.engine.status().budgets[0].limit_secs, 40 * 60);
    let token = t.engine.progress_ask("anki", "Anki", "cards").unwrap();
    t.engine.progress_approve("anki").unwrap();
    t.clock.advance(Duration::from_secs(24 * 3600));
    t.engine.tick().unwrap();
    assert_eq!(report(&mut t, &token, &ids(0, 200)).unwrap().counted, 0);
    assert_eq!(report(&mut t, &token, &ids(200, 220)).unwrap().counted, 20);
    assert_eq!(t.engine.status().budgets[0].limit_secs, 35 * 60);
}

#[test]
fn asking_to_report_is_bounded() {
    let mut t = T::with(BUNDLE);
    for bad in [
        ("Anki", "Anki", "cards"),
        ("anki", "", "cards"),
        ("anki", "Anki", " "),
    ] {
        assert!(
            t.engine.progress_ask(bad.0, bad.1, bad.2).is_err(),
            "{bad:?}"
        );
    }
    // Asking again before the answer replaces the token.
    let old = t.engine.progress_ask("app-0", "App", "things").unwrap();
    let new = t.engine.progress_ask("app-0", "App", "things").unwrap();
    assert!(t.engine.progress_report("app-0", &old, &[]).is_err());
    assert!(t.engine.progress_report("app-0", &new, &[]).is_ok());
    for i in 1..5 {
        let source = format!("app-{i}");
        t.engine.progress_ask(&source, "App", "things").unwrap();
    }
    assert!(t.engine.progress_ask("app-5", "App", "things").is_err());
    assert!(
        t.engine
            .progress_report("app-0", &new, &ids(0, 1001))
            .is_err()
    );
    // Another unit than the rule's is another thing.
    let mut t = T::with(&format!("{}{CARDS}", BUNDLE.trim_end()));
    let token = t.engine.progress_ask("anki", "Anki", "decks").unwrap();
    t.engine.progress_approve("anki").unwrap();
    t.clock.advance(Duration::from_secs(24 * 3600));
    t.engine.tick().unwrap();
    let r = t
        .engine
        .progress_report("anki", &token, &ids(0, 20))
        .unwrap();
    assert_eq!((r.counted, r.toward.len()), (20, 0));
}

const VIDEOS: &str = "
format: clockblock.bundle/v1
owner: { kind: personal }
rules:
  - id: shorts
    type: budget
    spec: { targets: [ { app: com.google.android.youtube/shorts }, { domain: youtube.com/shorts } ], limit: 5 videos }
";

impl T {
    /// Video `v` is in front for `secs`; `None` is the app's other pages.
    fn watch(&mut self, v: Option<&str>, secs: u64) {
        let app = "com.google.android.youtube";
        let target = Target::app(v.map_or(app.to_owned(), |_| format!("{app}/shorts")));
        let mut shown = Shown::from(target);
        shown.video = v.map(str::to_owned);
        for i in 0..=secs {
            if i > 0 {
                self.clock.advance(Duration::from_secs(1));
            }
            self.engine
                .report_activity(ActivityReport {
                    source: "android".into(),
                    kind: SourceKind::App,
                    state: ActivityState::Active,
                    targets: vec![shown.clone()],
                    ..ActivityReport::default()
                })
                .unwrap();
            self.engine.tick().unwrap();
        }
    }

    fn shorts(&self) -> (u32, Level) {
        let b = self.engine.status().budgets[0].clone();
        let shorts = Target::app("com.google.android.youtube/shorts");
        (b.videos.unwrap().used, self.level(&shorts))
    }
}

/// Five videos, however long they take; the sixth is blocked (ADR 0047).
#[test]
fn a_budget_can_count_videos() {
    use Level::{Allow, Block, Warn};
    let mut t = T::with(VIDEOS);
    assert_eq!(
        t.engine.desired_state().video_apps,
        ["com.google.android.youtube"]
    );
    t.watch(Some("a"), 600);
    assert_eq!(t.shorts(), (1, Allow));
    // Another one, then back: still two.
    t.watch(Some("b"), 5);
    t.watch(Some("a"), 5);
    assert_eq!(t.shorts(), (2, Allow));
    t.watch(None, 60);
    t.watch(Some("c"), 5);
    t.watch(Some("d"), 5);
    assert_eq!(t.shorts(), (4, Allow));
    t.watch(Some("e"), 5);
    assert_eq!(t.shorts(), (5, Warn));
    // The last one may be watched to its end, also after looking elsewhere.
    t.watch(None, 60);
    t.watch(Some("e"), 600);
    assert_eq!(t.shorts(), (5, Warn));
    t.watch(Some("f"), 0);
    assert_eq!(t.shorts(), (5, Block));
    assert_eq!(t.level(&Target::app("com.google.android.youtube")), Allow);
    assert_eq!(t.level(&Target::domain("youtube.com/shorts")), Block);
    // Trying again and again doesn't make it worse: raised to 7, 1 is left.
    for v in ["g", "h", "i"] {
        t.watch(Some(v), 1);
    }
    t.engine.set_dev_mode(true).unwrap();
    t.engine
        .apply_bundle(&VIDEOS.replace("5 videos", "7 videos"))
        .unwrap();
    assert_eq!(t.shorts(), (6, Allow));
    t.watch(Some("j"), 1);
    assert_eq!(t.shorts(), (7, Warn));
    t.watch(Some("k"), 1);
    assert_eq!(t.shorts(), (7, Block));
    t.clock.advance(Duration::from_secs(18 * 3600));
    t.engine.tick().unwrap();
    assert_eq!(t.shorts(), (0, Allow));
}

/// "This one, but not the next."
#[test]
fn one_video_each_visit() {
    use Level::{Allow, Block};
    let one = VIDEOS.replace("5 videos", "1 video, window: visit");
    let mut t = T::with(&one);
    t.watch(Some("a"), 60);
    assert_eq!(t.shorts(), (1, Allow));
    // Left and opened again from a chat: another visit.
    t.watch(None, 3);
    assert_eq!(t.shorts(), (0, Allow));
    t.watch(Some("b"), 10);
    assert_eq!(t.shorts(), (1, Allow));
    // Swiped on: blocked, and leaving because of that isn't a new visit yet.
    t.watch(Some("c"), 0);
    assert_eq!(t.shorts(), (1, Block));
    t.watch(None, 200);
    assert_eq!(t.shorts(), (1, Block));
    t.watch(None, 101);
    assert_eq!(t.shorts(), (0, Allow));
    // Nothing of it is kept or sent.
    t.watch(Some("d"), 1);
    t.engine.flush().unwrap();
    assert!(t.engine.store.usage(i32::MIN).unwrap().is_empty());
}

/// A phone's timer may be slower than someone who is back in four seconds.
#[test]
fn a_visit_ends_without_a_tick() {
    let mut t = T::with(&VIDEOS.replace("5 videos", "1 video, window: visit"));
    let app = "com.google.android.youtube";
    let mut see = |target: String, video: Option<&str>, secs: u64| {
        let mut shown = Shown::from(Target::app(target));
        shown.video = video.map(str::to_owned);
        t.engine
            .report_activity(ActivityReport {
                source: "android".into(),
                kind: SourceKind::App,
                state: ActivityState::Active,
                targets: vec![shown],
                ..ActivityReport::default()
            })
            .unwrap();
        let level = t.shorts().1;
        t.clock.advance(Duration::from_secs(secs));
        level
    };
    let shorts = format!("{app}/shorts");
    assert_eq!(see(shorts.clone(), Some("a"), 4), Level::Allow);
    see("org.launcher".into(), None, 4);
    assert_eq!(see(shorts.clone(), Some("b"), 4), Level::Allow);
    // A second away is not leaving.
    see("org.launcher".into(), None, 1);
    assert_eq!(see(shorts, Some("c"), 1), Level::Block);
}

/// Half an hour used must not read as 1,800,000 videos, nor the other way
/// round.
#[test]
fn a_budget_changed_to_videos_starts_at_zero() {
    let mut t = T::with(&VIDEOS.replace("5 videos", "30m"));
    t.engine.set_dev_mode(true).unwrap();
    t.watch(Some("a"), 600);
    let used = |t: &T| t.engine.status().budgets[0].used_secs;
    assert_eq!(used(&t), 600);
    t.engine.apply_bundle(VIDEOS).unwrap();
    assert_eq!(t.shorts(), (0, Level::Allow));
    t.watch(Some("b"), 1);
    assert_eq!(t.shorts(), (1, Level::Allow));
    t.engine
        .apply_bundle(&VIDEOS.replace("5 videos", "30m"))
        .unwrap();
    assert_eq!(used(&t), 600);
}

const PAUSES: &str = "
format: clockblock.bundle/v1
owner: { kind: personal }
rules:
  - id: evening
    type: schedule
    spec:
      targets: [ { domain: bsky.app }, { domain: reddit.com } ]
      when: [ { start: \"00:00\", end: \"00:00\" } ]
      level: { friction: { kind: type_phrase, text: Not now } }
";

/// A pause is got past for a while, for one site, with the right sentence
/// (ADR 0048).
#[test]
fn a_sentence_gets_past_a_pause_for_a_while() {
    let mut t = T::with(PAUSES);
    let pause = t.level(&bsky());
    assert_eq!(pause.rank(), 2);
    let m = Target::domain("m.bsky.app");
    let task = t.engine.explain(&m).pause.unwrap();
    assert_eq!(
        json(&task),
        r#"{"kind":"phrase","text":"Not now","lasts_secs":900}"#
    );
    for wrong in [None, Some("not"), Some("")] {
        assert!(t.engine.pass_pause(&m, wrong).is_err());
    }
    assert_eq!(t.level(&m), pause);
    t.engine.pass_pause(&m, Some("not NOW.")).unwrap();
    // For the whole site, but not for the rule's other ones.
    assert_eq!(t.level(&bsky()), Level::Allow);
    assert_eq!(t.level(&Target::domain("reddit.com")), pause);
    t.clock.advance(Duration::from_secs(899));
    t.engine.tick().unwrap();
    assert_eq!(t.level(&bsky()), Level::Allow);
    t.clock.advance(Duration::from_secs(1));
    t.engine.tick().unwrap();
    assert_eq!(t.level(&bsky()), pause);
}

#[test]
fn a_stricter_level_ends_a_pass() {
    // Paused at 30 min, blocked at 31.
    let mut t = T::with(
        "
format: clockblock.bundle/v1
owner: { kind: personal }
rules:
  - { id: b, type: budget, spec: { targets: [ { domain: bsky.app } ], limit: 30m } }
",
    );
    t.spend(30 * MIN, SourceKind::Browser, &[bsky()]);
    assert_eq!(t.level(&bsky()).rank(), 2);
    t.engine.pass_pause(&bsky(), None).unwrap();
    assert_eq!(t.level(&bsky()), Level::Allow);
    t.spend(MIN, SourceKind::Browser, &[bsky()]);
    assert_eq!(t.level(&bsky()), Level::Block);
    assert!(t.engine.pass_pause(&bsky(), None).is_err());
}

/// A part of a site under another rule has a pause of its own, though it asks
/// for the same.
#[test]
fn a_pass_is_for_the_rules_behind_the_pause() {
    let two = format!(
        "{PAUSES}  - id: messages
    type: schedule
    spec:
      targets: [ {{ domain: bsky.app/messages }} ]
      when: [ {{ start: \"00:00\", end: \"00:00\" }} ]
      level: {{ friction: {{ kind: type_phrase, text: Not now }} }}
"
    );
    let mut t = T::with(&two);
    t.engine.pass_pause(&bsky(), Some("not now")).unwrap();
    assert_eq!(t.level(&bsky()), Level::Allow);
    assert_eq!(t.level(&Target::domain("bsky.app/messages")).rank(), 2);
    assert_eq!(t.level(&Target::domain("bsky.app/feeds")), Level::Allow);
}

#[test]
fn a_code_is_known_again_but_not_kept() {
    let code = code_of("4006381333931").unwrap();
    assert!(!code.contains("4006381333931"));
    assert_ne!(code, code_of("4006381333931").unwrap());
    assert!(code_of(" ").is_err());
    let mut t = T::with(&PAUSES.replace(
        "{ kind: type_phrase, text: Not now }",
        &format!("{{ kind: scan, code: \"{code}\", label: Shampoo }}"),
    ));
    assert_eq!(
        json(&t.engine.explain(&bsky()).pause.unwrap()),
        r#"{"kind":"scan","label":"Shampoo","secs":180,"lasts_secs":900}"#
    );
    let e = t.engine.pass_pause(&bsky(), Some("4006381333948"));
    assert_eq!(e.unwrap_err().to_string(), "That is another code.");
    t.engine.pass_pause(&bsky(), Some("4006381333931")).unwrap();
    assert_eq!(t.level(&bsky()), Level::Allow);
}

/// How long a pass lasts is a setting; longer is looser.
#[test]
fn turning_back_counts_for_the_day() {
    let mut t = T::with(PAUSES);
    let paused = Target::domain("bsky.app");
    assert_eq!(t.engine.turn_back(&paused).unwrap(), 1);
    assert_eq!(t.engine.turn_back(&paused).unwrap(), 2);
    // Nothing asked for a pause here.
    assert_eq!(
        t.engine.turn_back(&Target::domain("example.org")).unwrap(),
        2
    );
    assert_eq!(t.engine.status().turned_back, 2);
    assert_eq!(t.engine.explain(&paused).turned_back, 2);
    t.clock.advance(Duration::from_secs(24 * 3600));
    assert_eq!(t.engine.turned_back(), 0);
}

#[test]
fn a_pass_lasts_as_long_as_set() {
    let set = |m: u32| {
        let s = format!("settings: {{ pause: {{ lasts: {m}m }} }}\nrules:");
        PAUSES.replace("rules:", &s)
    };
    let mut t = T::with(&set(5));
    t.engine.pass_pause(&bsky(), Some("not now")).unwrap();
    t.clock.advance(5 * MIN);
    t.engine.tick().unwrap();
    assert_eq!(t.level(&bsky()).rank(), 2);
    let r = t.engine.apply_bundle(&set(60)).unwrap();
    assert_eq!(r.pending.len(), 1, "{r:?}");
    assert!(t.engine.apply_bundle(&set(0)).is_err());
}
