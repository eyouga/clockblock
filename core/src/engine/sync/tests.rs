//! Enrolled mode against canned server answers.

use std::sync::Arc;

use clockblock_model::level::Level;
use clockblock_model::target::Target;
use clockblock_model::time::{Clock, FakeClock, UnixMillis};
use clockblock_model::usage::Counter;

use super::*;
use crate::engine::{ActivityReport, BudgetStatus, EngineConfig, Notice, SourceKind};
use crate::ports::ActivityState;
use crate::store::{Store, UsageRow};

/// 2026-12-14 (Monday) 10:00 in Paris.
pub(in crate::engine) const START: i64 = 1_797_238_800_000;

const BUNDLE: &str = r#"
format: clockblock.bundle/v1
categories:
  - id: social
    preset: clockblock/social@1
  - id: video
    matchers: [ { kind: domain, pattern: youtube.com } ]
rules:
  - id: social-daily
    type: budget
    spec: { targets: [ { category: social } ], limit: 30m }
  - id: no-video-mornings
    type: schedule
    spec:
      targets: [ { category: video } ]
      when: [ { start: "08:00", end: "12:00" } ]
"#;

/// Time counted on this device only, ending at [`START`].
fn counted(lineage: LineageId, day: i32, secs: u64) -> UsageRow {
    let mut own = Counter::default();
    own.count(START, Duration::from_secs(secs));
    UsageRow {
        lineage,
        day,
        own,
        generation: 0,
        shared: None,
    }
}

pub(in crate::engine) struct T {
    pub(in crate::engine) clock: Arc<FakeClock>,
    pub(in crate::engine) engine: Engine,
}

impl T {
    pub(in crate::engine) fn new() -> Self {
        T::with(BUNDLE)
    }

    fn with(bundle: &str) -> Self {
        let clock = Arc::new(FakeClock::new(UnixMillis(START)));
        let c: Arc<dyn Clock> = clock.clone();
        let mut engine = Engine::open(
            Store::in_memory().unwrap(),
            c,
            Box::new(|_| 3600),
            EngineConfig::default(),
        )
        .unwrap();
        engine.apply_bundle(bundle).unwrap();
        T { clock, engine }
    }

    fn enroll(&mut self) {
        self.enroll_as("u1");
    }

    pub(in crate::engine) fn enroll_as(&mut self, user: &str) {
        self.engine
            .set_enrollment(&Enrollment {
                url: "http://192.168.1.20:8080".into(),
                token: "cbd_test".into(),
                device_id: "d1".into(),
                user_id: user.into(),
                user_name: "Lucien".into(),
                device_name: "biggie".into(),
            })
            .unwrap();
    }

    /// Enrolled, joined at version 1, with the scope as it is here.
    pub(in crate::engine) fn joined() -> Self {
        T::joined_with(BUNDLE)
    }

    fn joined_with(bundle: &str) -> Self {
        T::with(bundle).join()
    }

    fn join(self) -> Self {
        let mut t = self;
        t.enroll();
        let out = t.engine.sync_request().unwrap().unwrap();
        let join = &out.body["join"];
        let answer = json!({ "version": 1, "joined": "import",
            "scope": { "bundle": join["bundle"], "lineages": join["lineages"], "pending": [] } });
        let r = t.answer(&out, 200, answer);
        assert_eq!((r.outcome, r.changed.len()), (SyncOutcome::Synced, 0));
        t
    }

    pub(in crate::engine) fn answer(
        &mut self,
        out: &Outgoing,
        status: u16,
        body: Value,
    ) -> SyncReport {
        self.engine
            .sync_answer(out, Ok((status, body.to_string())))
            .unwrap()
    }

    fn edit(&mut self, from: &str, to: &str) {
        let b = BUNDLE.replace(from, to);
        self.engine.apply_bundle(&b).unwrap();
    }

    fn limit(&self, rule: &str) -> Value {
        let b = self.engine.bundle_value();
        let r = b["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == rule);
        r.map_or(Value::Null, |r| r["spec"]["limit"].clone())
    }
}

#[test]
fn joining_sends_the_whole_scope_as_copies() {
    let mut t = T::new();
    assert_eq!(t.engine.sync_request().unwrap().map(|o| o.url), None);
    assert!(!t.engine.sync_due().unwrap());
    t.enroll();
    assert!(t.engine.sync_due().unwrap());

    let out = t.engine.sync_request().unwrap().unwrap();
    assert_eq!(out.url, "http://192.168.1.20:8080/api/v1/sync");
    assert_eq!(out.token, "cbd_test");
    let join = &out.body["join"];
    let social = &join["bundle"]["categories"][0];
    assert_eq!(social["id"], "social");
    assert!(social.get("preset").is_none(), "a copy: {social}");
    assert!(!social["matchers"].as_array().unwrap().is_empty());
    assert_eq!(join["lineages"].as_object().unwrap().len(), 2);
    assert!(out.body.get("changes").is_none());
    // One sync at a time.
    assert!(t.engine.sync_request().unwrap().is_none());
    assert!(!t.engine.sync_due().unwrap());
}

#[test]
fn edits_go_through_the_outbox_in_order() {
    let mut t = T::joined();
    assert!(!t.engine.sync_due().unwrap(), "synced 30 s ago at most");
    t.edit("limit: 30m", "limit: 20m");
    assert_eq!(
        t.limit("social-daily"),
        "20m",
        "a tighten applies here at once"
    );
    assert!(t.engine.sync_due().unwrap(), "an edit syncs at once");
    t.edit("limit: 30m", "limit: 1h");
    assert_eq!(t.limit("social-daily"), "20m", "a loosen waits");

    let out = t.engine.sync_request().unwrap().unwrap();
    assert_eq!(out.body["version"], 1);
    let changes = out.body["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["def"]["spec"]["limit"], "20m");
    assert_eq!(changes[1]["def"]["spec"]["limit"], "1h");
    assert_eq!(changes[0]["position"], 0);
    // The waiting change is known by the id its edit was sent with.
    let pending = t.engine.store.pending().unwrap();
    assert_eq!(pending[0].change_id.as_deref(), changes[1]["id"].as_str());

    // Cancelled before the server answered: the cancel follows the edit.
    t.engine.sync_clock.in_flight = false;
    t.engine.cancel_pending(pending[0].id).unwrap();
    let out = t.engine.sync_request().unwrap().unwrap();
    assert_eq!(out.body["cancel"], json!([changes[1]["id"]]));
    assert_eq!(t.engine.sync_status().unwrap().queued, 3);
    let r = t.answer(&out, 200, json!({ "version": 2 }));
    assert_eq!(r.outcome, SyncOutcome::Synced);
    assert_eq!(t.engine.sync_status().unwrap().queued, 0);
}

#[test]
fn the_servers_scope_replaces_the_local_one() {
    let mut t = T::joined();
    let old = t.engine.store.lineage_of("social-daily").unwrap().unwrap();
    t.engine
        .store
        .put_usage(&counted(old, t.engine.today(), 600))
        .unwrap();
    let out = t.engine.sync_request().unwrap().unwrap();
    // The phone changed the limit; a removal waits on the server.
    let mut bundle = t.engine.bundle_value();
    bundle["categories"] = out_categories(&t);
    bundle["rules"][0]["spec"]["limit"] = json!("45m");
    let server_lineage = Uuid::new_v4();
    let waiting = Uuid::new_v4();
    let answer = json!({ "version": 5, "scope": {
        "bundle": bundle,
        "lineages": { "social-daily": server_lineage },
        "pending": [ { "id": waiting, "kind": "rule", "item_id": "no-video-mornings",
                       "def": null, "direction": "loosen",
                       "summary": "remove rule no-video-mornings (loosen)",
                       "requested_at_ms": START, "effective_at_ms": START + 86_400_000 } ] } });
    let r = t.answer(&out, 200, answer);
    assert_eq!(r.changed, ["change rule social-daily (loosen)"]);
    assert_eq!(t.limit("social-daily"), "45m");
    assert_eq!(t.engine.sync_status().unwrap().version, Some(5));

    let h = t.engine.history(None, 1).unwrap();
    assert_eq!(h[0].summary, "change rule social-daily (loosen) · synced");
    let p = t.engine.store.pending().unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].change_id, Some(waiting.to_string()));
    assert_eq!(p[0].new_def, None);
    // Today's usage follows the rule to the server's lineage.
    assert_eq!(
        t.engine.store.lineage_of("social-daily").unwrap(),
        Some(LineageId(server_lineage))
    );
    let usage = t.engine.store.usage(0).unwrap();
    assert_eq!(
        usage,
        [counted(LineageId(server_lineage), t.engine.today(), 600)]
    );
}

#[test]
fn usage_follows_its_lineage_to_a_renamed_rule() {
    // The phone's `social-daily` clashed with another device's: the server
    // kept the phone's as `social-daily-2`, with the phone's lineage, and
    // `social-daily` is now the other device's rule.
    let mut t = T::joined();
    let phone = t.engine.store.lineage_of("social-daily").unwrap().unwrap();
    let today = t.engine.today();
    let ten = counted(phone, today, 600);
    t.engine.store.put_usage(&ten).unwrap();
    t.engine.load_usage(t.engine.now()).unwrap();
    let out = t.engine.sync_request().unwrap().unwrap();
    let mut bundle = t.engine.bundle_value();
    bundle["categories"] = out_categories(&t);
    let mut theirs = bundle["rules"][0].clone();
    theirs["spec"]["limit"] = json!("2h");
    bundle["rules"][0]["id"] = json!("social-daily-2");
    bundle["rules"].as_array_mut().unwrap().insert(0, theirs);
    let other = Uuid::new_v4();
    let answer = json!({ "version": 2, "scope": { "bundle": bundle,
        "lineages": { "social-daily": other, "social-daily-2": phone.0 } } });
    t.answer(&out, 200, answer);

    assert_eq!(t.limit("social-daily"), "2h");
    assert_eq!(t.limit("social-daily-2"), "30m");
    let s = &t.engine.store;
    assert_eq!(s.lineage_of("social-daily-2").unwrap(), Some(phone));
    assert_eq!(
        s.lineage_of("social-daily").unwrap(),
        Some(LineageId(other))
    );
    // Not moved onto the other device's rule.
    assert_eq!(s.usage(0).unwrap(), [ten]);
}

fn out_categories(t: &T) -> Value {
    serde_json::to_value(t.engine.ruleset.categories.values().collect::<Vec<_>>()).unwrap()
}

#[test]
fn edits_made_during_a_sync_go_first() {
    let mut t = T::joined();
    let out = t.engine.sync_request().unwrap().unwrap();
    t.edit("limit: 30m", "limit: 10m");
    let mut bundle = t.engine.bundle_value();
    bundle["categories"] = out_categories(&t);
    bundle["rules"][0]["spec"]["limit"] = json!("30m");
    let r = t.answer(
        &out,
        200,
        json!({ "version": 2, "scope": { "bundle": bundle } }),
    );
    assert!(r.again);
    assert_eq!(t.limit("social-daily"), "10m", "not undone");
    assert_eq!(
        t.engine.sync_status().unwrap().version,
        None,
        "fetch it all again"
    );
    assert!(t.engine.sync_due().unwrap());
}

#[test]
fn a_refusal_drops_the_edits_and_syncs_again() {
    let mut t = T::joined();
    t.edit("limit: 30m", "limit: 10m");
    let out = t.engine.sync_request().unwrap().unwrap();
    let r = t.answer(
        &out,
        422,
        json!({ "error": "refused", "message": "rule x: unknown category y" }),
    );
    assert_eq!(r.outcome, SyncOutcome::Refused);
    assert!(r.again);
    let s = t.engine.sync_status().unwrap();
    assert_eq!((s.queued, s.version), (0, None));
    assert!(s.last_error.unwrap().contains("unknown category y"));
    let _ = Notice::SyncRefused {
        message: String::new(),
    };
}

#[test]
fn offline_backs_off_and_revoked_goes_standalone() {
    let mut t = T::joined();
    t.edit("limit: 30m", "limit: 10m");
    let out = t.engine.sync_request().unwrap().unwrap();
    let r = t
        .engine
        .sync_answer(&out, Err("cannot reach the server".into()))
        .unwrap();
    assert_eq!(r.outcome, SyncOutcome::Offline);
    assert!(!t.engine.sync_due().unwrap());
    t.clock.advance(Duration::from_secs(31));
    assert!(t.engine.sync_due().unwrap());
    assert_eq!(t.engine.sync_status().unwrap().queued, 1, "kept for later");

    let out = t.engine.sync_request().unwrap().unwrap();
    let r = t.answer(
        &out,
        401,
        json!({ "error": "revoked", "message": "revoked" }),
    );
    assert_eq!(r.outcome, SyncOutcome::Revoked);
    let s = t.engine.sync_status().unwrap();
    assert!(!s.enrolled && s.queued == 0);
    assert_eq!(t.limit("social-daily"), "10m", "the rules stay");
}

#[test]
fn join_required_sends_the_scope_again() {
    let mut t = T::joined();
    let out = t.engine.sync_request().unwrap().unwrap();
    let r = t.answer(
        &out,
        409,
        json!({ "error": "join_required", "message": "join" }),
    );
    assert!(r.again);
    let out = t.engine.sync_request().unwrap().unwrap();
    assert!(out.body.get("join").is_some());
}

#[test]
fn server_addresses_are_checked() {
    assert_eq!(
        clean_server_url(" cb.example.org/ ", false).as_deref(),
        Ok("https://cb.example.org")
    );
    assert_eq!(
        clean_server_url("http://192.168.1.20:8080", true).as_deref(),
        Ok("http://192.168.1.20:8080")
    );
    assert!(clean_server_url("http://192.168.1.20:8080", false).is_err());
    assert!(clean_server_url("ftp://x", true).is_err());
    assert!(clean_server_url("https://", true).is_err());
}

// ---- combined budgets (ADR 0042) --------------------------------------------------

const MIN: u64 = 60;

impl T {
    /// Looks at Bluesky for `secs`, in 5 s steps; then at nothing.
    fn spend(&mut self, secs: u64) -> Vec<Notice> {
        let report = |targets: Vec<crate::engine::Shown>| ActivityReport {
            source: "zen".into(),
            kind: SourceKind::Browser,
            state: ActivityState::Active,
            targets,
            ..ActivityReport::default()
        };
        let mut notices = Vec::new();
        let site = vec![Target::domain("bsky.app").into()];
        self.engine.report_activity(report(site.clone())).unwrap();
        for _ in 0..secs / 5 {
            self.clock.advance(Duration::from_secs(5));
            self.engine.report_activity(report(site.clone())).unwrap();
            notices.extend(self.engine.tick().unwrap().notices);
        }
        self.engine.report_activity(report(vec![])).unwrap();
        notices
    }

    /// Syncs; `total` is the combined time in minutes, given this device's.
    fn hear(&mut self, total: impl Fn(u64) -> u64) -> Value {
        let out = self.engine.sync_request().unwrap().unwrap();
        let sent = out.body["usage"][0].clone();
        let own = sent["used_ms"].as_u64().unwrap();
        let mut told = json!({ "lineage": sent["lineage"], "window_day": sent["window_day"],
                               "generation": sent["generation"], "used_ms": own,
                               "combined_ms": total(own / 60_000) * 60_000 });
        if let Some(h) = sent.get("window_hour") {
            told["window_hour"] = h.clone();
        }
        let answer = json!({ "version": 1, "scope": null,
            "server_time_ms": self.clock.now().wall.0, "usage": [told] });
        let r = self.answer(&out, 200, answer);
        assert_eq!(r.outcome, SyncOutcome::Synced);
        sent
    }

    fn budget(&self) -> BudgetStatus {
        self.engine.status().budgets[0].clone()
    }

    /// `(used, of which elsewhere)`, in minutes.
    fn used(&self) -> (u64, u64) {
        let b = self.budget();
        (b.used_secs / 60, b.elsewhere_secs / 60)
    }

    fn restart(&mut self) {
        self.engine.flush().unwrap();
        let store = std::mem::replace(&mut self.engine.store, Store::in_memory().unwrap());
        let c: Arc<dyn Clock> = self.clock.clone();
        self.engine = Engine::open(store, c, Box::new(|_| 3600), EngineConfig::default()).unwrap();
    }
}

#[test]
fn other_devices_time_counts_and_survives_offline_and_restarts() {
    let mut t = T::joined();
    t.spend(5 * MIN);
    assert_eq!(t.used(), (5, 0));
    let sent = t.hear(|own| own + 10);
    assert_eq!(sent["used_ms"], 5 * 60_000);
    assert_eq!(sent["spans"], json!([[START, START + 5 * 60_000]]));
    assert_eq!(t.used(), (15, 10));
    // Offline from here: own time goes on top of what was heard.
    t.spend(4 * MIN);
    assert_eq!(t.used(), (19, 10));
    t.restart();
    assert_eq!(t.used(), (19, 10));
    // Leaving gives no time back.
    t.engine.leave_sync().unwrap();
    assert_eq!(t.used(), (19, 10));
    t.restart();
    assert_eq!(t.used(), (19, 10));
}

/// Rules sync never carries them; history does, once the user said yes
/// (ADR 0043).
#[test]
fn titles_and_addresses_are_not_sent() {
    let mut t = T::joined();
    for _ in 0..12 {
        t.engine
            .report_activity(ActivityReport {
                source: "zen".into(),
                kind: SourceKind::Browser,
                state: ActivityState::Active,
                targets: vec![crate::engine::Shown {
                    target: Target::domain("bsky.app"),
                    name: None,
                    title: Some("Secret title".into()),
                    url: Some("https://bsky.app/private-path".into()),
                    video: None,
                }],
                ..ActivityReport::default()
            })
            .unwrap();
        t.clock.advance(Duration::from_secs(5));
        t.engine.tick().unwrap();
    }
    t.engine.flush().unwrap();
    let today = t.engine.today();
    let kept = t
        .engine
        .timeline(today, 0, crate::engine::Whose::This)
        .unwrap();
    assert_eq!(
        kept.blocks[0].lines[0].title.as_deref(),
        Some("Secret title")
    );
    let sent = t.engine.sync_request().unwrap().unwrap().body.to_string();
    assert!(sent.contains("used_ms"));
    assert!(!sent.contains("Secret title") && !sent.contains("private-path"));
}

#[test]
fn spans_are_sent_only_when_they_are_news() {
    let mut t = T::joined();
    t.spend(MIN);
    assert!(t.hear(|own| own).get("spans").is_some());
    let again = t.hear(|own| own + 3);
    assert_eq!(
        (&again["used_ms"], again.get("spans")),
        (&json!(60_000), None)
    );
    assert_eq!(t.used(), (4, 3));
    t.spend(MIN);
    assert!(t.hear(|own| own + 3).get("spans").is_some());
    // A restart does not know what the server holds: once more.
    t.restart();
    assert!(t.hear(|own| own + 3).get("spans").is_some());
    assert!(t.hear(|own| own + 3).get("spans").is_none());
}

#[test]
fn the_server_remembers_what_a_crash_lost() {
    let mut t = T::joined();
    t.spend(2 * MIN);
    let out = t.engine.sync_request().unwrap().unwrap();
    let sent = out.body["usage"][0].clone();
    // Counted while the request was under way.
    t.spend(MIN);
    let answer = json!({ "version": 1, "usage": [ {
        "lineage": sent["lineage"], "window_day": sent["window_day"], "generation": 0,
        "used_ms": 6 * 60_000, "combined_ms": 8 * 60_000 } ] });
    t.answer(&out, 200, answer);
    assert_eq!(t.used(), (9, 2), "6 known + 1 since, and 2 elsewhere");
}

#[test]
fn a_budget_used_up_elsewhere_blocks_here_and_says_so_when_used() {
    let mut t = T::joined();
    let bsky = Target::domain("bsky.app");
    t.hear(|_| 25);
    // In a pocket: no announcement, whatever the Mac does.
    assert!(t.engine.tick().unwrap().notices.is_empty());
    assert_eq!(t.engine.desired_state().level_for(&bsky), Level::Warn);
    t.clock.advance(Duration::from_secs(3600));
    let notices = t.spend(10);
    let said = |n: &Notice| {
        matches!(
            n,
            Notice::Budget {
                level: Level::Warn,
                ..
            }
        )
    };
    assert!(matches!(notices.as_slice(), [n] if said(n)), "{notices:?}");
    let before = t.engine.desired_state().version;
    t.hear(|_| 31);
    assert_eq!(t.engine.desired_state().level_for(&bsky), Level::Block);
    assert!(t.engine.desired_state().version > before);
}

#[test]
fn an_older_server_leaves_each_device_its_own_time() {
    let mut t = T::joined();
    t.spend(5 * MIN);
    let out = t.engine.sync_request().unwrap().unwrap();
    t.answer(&out, 200, json!({ "version": 1, "scope": null }));
    assert_eq!(t.used(), (5, 0));
    assert!(!t.engine.sync_due().unwrap(), "and doesn't make it hurry");
}

#[test]
#[cfg_attr(
    not(any(debug_assertions, feature = "dev-mode")),
    ignore = "this build has no dev mode"
)]
fn budgets_that_are_not_combined_stay_here() {
    let mut t = T::joined();
    t.spend(5 * MIN);
    t.hear(|own| own + 10);
    let alone = BUNDLE.replace("limit: 30m", "limit: 30m, combined: false");
    t.engine.apply_bundle(&alone).unwrap();
    assert_eq!(t.used(), (15, 10), "a loosen waits");
    t.clock.advance(Duration::from_secs(5));
    let id = t.engine.pending().unwrap()[0].id;
    t.engine.set_dev_mode(true).unwrap();
    t.engine.apply_pending_now(id).unwrap();
    assert_eq!(t.used(), (5, 0));
    let out = t.engine.sync_request().unwrap().unwrap();
    assert_eq!(out.body["usage"], json!([]));
}

#[test]
#[cfg_attr(
    not(any(debug_assertions, feature = "dev-mode")),
    ignore = "this build has no dev mode"
)]
fn a_reset_is_sent_and_a_later_generation_drops_the_count() {
    let mut t = T::joined();
    t.engine.set_dev_mode(true).unwrap();
    t.spend(5 * MIN);
    t.hear(|own| own + 10);
    t.engine.reset_usage(None).unwrap();
    assert_eq!(t.used(), (0, 0));
    assert!(t.engine.sync_due().unwrap());
    let out = t.engine.sync_request().unwrap().unwrap();
    let u = out.body["usage"][0].clone();
    let window = json!({ "lineage": u["lineage"], "window_day": u["window_day"] });
    assert_eq!(out.body["reset_usage"], json!([window]));
    let told = |generation: i64, own: u64, all: u64| {
        json!({ "version": 1, "usage": [ {
            "lineage": u["lineage"], "window_day": u["window_day"], "generation": generation,
            "used_ms": own * 60_000, "combined_ms": all * 60_000 } ] })
    };
    t.answer(&out, 200, told(1, 0, 0));
    assert_eq!(t.used(), (0, 0));
    t.spend(2 * MIN);
    let out = t.engine.sync_request().unwrap().unwrap();
    assert!(out.body.get("reset_usage").is_none(), "sent once");
    assert_eq!(out.body["usage"][0]["generation"], 1);
    // Another device reset it meanwhile.
    t.spend(MIN);
    t.answer(&out, 200, told(2, 0, 0));
    assert_eq!(t.used(), (1, 0), "only the time since");
}

#[test]
fn spans_follow_the_servers_clock() {
    let mut c = SyncClock::default();
    let at = |wall: i64, mono_s: u64| Timestamp {
        wall: UnixMillis(wall),
        mono: clockblock_model::time::MonotonicNanos(mono_s * 1_000_000_000),
    };
    c.offset_ms = -500;
    assert_eq!(c.server_ms(at(10_000, 0)), 9_500);
    c.heard = Some((at(10_000, 0), 20_000));
    assert_eq!(c.server_ms(at(15_000, 5)), 25_000);
    // Set back an hour: monotonic time goes on.
    assert_eq!(c.server_ms(at(10_000 - 3_600_000, 5)), 25_000);
    // Slept for an hour: monotonic time stopped.
    assert_eq!(c.server_ms(at(10_000 + 3_600_000, 5)), 3_620_000);
}

#[test]
fn kept_time_follows_what_other_devices_did() {
    const EARN: &str = "
  - id: anki
    type: earning
    spec: { budget: social-daily, targets: [ { app: net.ankiweb.dtop } ], every: 1m, gives: 1m, at_most: 20m, keep: 1h }
";
    let mut t = T::with(&format!("{}{EARN}", BUNDLE.trim_end()));
    t.clock.advance(Duration::from_secs(24 * 3600));
    t.engine.tick().unwrap();
    let mut t = t.join();
    let budget = t.engine.store.lineage_of("social-daily").unwrap().unwrap();
    let yesterday = t.engine.today() - 1;
    // Yesterday, together: `used` minutes on the budget, 20 in Anki.
    let sync = |t: &mut T, used: u64| {
        let out = t.engine.sync_request().unwrap().unwrap();
        let sent = out.body["usage"].as_array().unwrap().clone();
        let answers: Vec<Value> = sent
            .iter()
            .map(|u| {
                let of_budget = u["lineage"] == json!(budget.0);
                let minutes = match u["window_day"] == json!(yesterday) {
                    false => 0,
                    true if of_budget => used,
                    true => 20,
                };
                json!({ "lineage": u["lineage"], "window_day": u["window_day"], "generation": 0,
                        "used_ms": u["used_ms"], "combined_ms": minutes * 60_000 })
            })
            .collect();
        t.answer(&out, 200, json!({ "version": 1, "usage": answers }));
        sent.len()
    };
    // Today's two windows, and the 13 days before.
    assert_eq!(sync(&mut t, 0), 28);
    assert_eq!(t.budget().limit_secs, 50 * 60);
    assert_eq!(sync(&mut t, 0), 2, "those don't change often");
    // A phone that was offline comes back and had used 40.
    t.clock.advance(KEPT_EVERY);
    assert_eq!(sync(&mut t, 40), 28);
    assert_eq!(t.budget().limit_secs, 40 * 60);
}

#[test]
fn an_hour_is_shared_by_its_day_and_hour() {
    let mut t = T::joined_with(&BUNDLE.replace("limit: 30m", "limit: 10m, window: hour"));
    t.spend(180);
    let sent = t.hear(|own| own + 5);
    assert_eq!(sent["window_hour"], 10);
    assert_eq!(sent["window_day"], t.engine.today());
    assert_eq!(t.used(), (8, 5));
    // The next hour is its own.
    t.clock.advance(Duration::from_secs(3600));
    t.engine.tick().unwrap();
    assert_eq!(t.used(), (0, 0));
    assert_eq!(t.hear(|own| own)["window_hour"], 11);
}

#[test]
fn a_sync_carries_no_more_than_the_server_takes() {
    let mut t = T::joined();
    let l = t.engine.store.lineage_of("social-daily").unwrap().unwrap();
    let today = t.engine.today();
    let spans: Vec<(i64, i64)> = (0..8000).map(|i| (i * 10, i * 10 + 1)).collect();
    for day in today - 3..=today {
        let mut u = counted(l, day, 600);
        u.own.spans = spans.clone().into();
        t.engine.store.put_usage(&u).unwrap();
    }
    t.engine.load_usage(t.engine.now()).unwrap();
    let days = |t: &mut T| {
        let out = t.engine.sync_request().unwrap().unwrap();
        let sent = out.body["usage"].as_array().unwrap().clone();
        let answers: Vec<Value> = sent
            .iter()
            .map(|u| {
                json!({ "lineage": u["lineage"], "window_day": u["window_day"], "generation": 0,
                        "used_ms": u["used_ms"], "combined_ms": u["used_ms"] })
            })
            .collect();
        t.answer(&out, 200, json!({ "version": 1, "usage": answers }));
        sent.iter()
            .map(|u| today as i64 - u["window_day"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(days(&mut t), [0, 1], "newest first");
    assert_eq!(days(&mut t), [0, 2, 3], "then the rest");
    assert_eq!(days(&mut t), [0]);
}

/// A rule of a kind only a newer version knows: the others still sync, and
/// this one arrives once the app is updated.
#[test]
fn rules_from_a_newer_version_do_not_stop_the_others() {
    let mut t = T::joined();
    t.edit("limit: 30m", "limit: 20m");
    let out = t.engine.sync_request().unwrap().unwrap();
    let mut bundle = t.engine.bundle_value();
    bundle["rules"][0]["spec"]["limit"] = json!("10m");
    bundle["rules"][1]["spec"]["on_full_moon"] = json!(true);
    let rules = bundle["rules"].as_array_mut().unwrap();
    rules.push(json!({ "id": "tides", "type": "moon", "spec": {} }));
    let answer = json!({ "version": 5, "scope": { "bundle": bundle, "pending": [] } });
    let r = t.answer(&out, 200, answer);
    assert_eq!(r.outcome, SyncOutcome::Synced);
    assert_eq!(r.changed.len(), 1, "{:?}", r.changed);
    assert_eq!(t.limit("social-daily"), "10m");
    // The one it had stays as it was.
    let rules = t.engine.bundle_value()["rules"].clone();
    assert_eq!(rules.as_array().unwrap().len(), 2);
    let s = t.engine.sync_status().unwrap();
    assert_eq!(s.unreadable, ["rule no-video-mornings", "rule tides"]);
    assert_eq!(s.version, Some(5));

    // Updating restarts it: it asks for the whole scope again.
    t.restart();
    assert_eq!(t.engine.sync_status().unwrap().version, None);
    let out = t.engine.sync_request().unwrap().unwrap();
    let scope = json!({ "bundle": t.engine.bundle_value(), "pending": [] });
    t.answer(&out, 200, json!({ "version": 5, "scope": scope }));
    let s = t.engine.sync_status().unwrap();
    assert!(s.unreadable.is_empty());
    assert_eq!(s.version, Some(5));
}
