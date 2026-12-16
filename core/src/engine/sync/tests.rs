//! Enrolled mode against canned server answers.

use std::sync::Arc;

use clockblock_model::time::{Clock, FakeClock, UnixMillis};

use super::*;
use crate::engine::{EngineConfig, Notice};
use crate::store::Store;

/// 2026-12-14 (Monday) 10:00 in Paris.
const START: i64 = 1_797_238_800_000;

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

struct T {
    clock: Arc<FakeClock>,
    engine: Engine,
}

impl T {
    fn new() -> Self {
        let clock = Arc::new(FakeClock::new(UnixMillis(START)));
        let c: Arc<dyn Clock> = clock.clone();
        let mut engine = Engine::open(
            Store::in_memory().unwrap(),
            c,
            Box::new(|_| 3600),
            EngineConfig::default(),
        )
        .unwrap();
        engine.apply_bundle(BUNDLE).unwrap();
        T { clock, engine }
    }

    fn enroll(&mut self) {
        self.engine
            .set_enrollment(&Enrollment {
                url: "http://192.168.1.20:8080".into(),
                token: "cbd_test".into(),
                device_id: "d1".into(),
                user_id: "u1".into(),
                user_name: "Lucien".into(),
                device_name: "biggie".into(),
            })
            .unwrap();
    }

    /// Enrolled, joined at version 1, with the scope as it is here.
    fn joined() -> Self {
        let mut t = T::new();
        t.enroll();
        let out = t.engine.sync_request().unwrap().unwrap();
        let join = &out.body["join"];
        let answer = json!({ "version": 1, "joined": "import",
            "scope": { "bundle": join["bundle"], "lineages": join["lineages"], "pending": [] } });
        let r = t.answer(&out, 200, answer);
        assert_eq!((r.outcome, r.changed.len()), (SyncOutcome::Synced, 0));
        t
    }

    fn answer(&mut self, out: &Outgoing, status: u16, body: Value) -> SyncReport {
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
        .put_usage(old, t.engine.today(), Duration::from_secs(600))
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
        [(
            LineageId(server_lineage),
            t.engine.today(),
            Duration::from_secs(600)
        )]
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
    let ten = Duration::from_secs(600);
    t.engine.store.put_usage(phone, today, ten).unwrap();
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
    assert_eq!(s.usage(0).unwrap(), [(phone, today, ten)]);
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
