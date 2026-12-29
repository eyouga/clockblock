//! Personal sync against a throwaway database: the owner's Mac joins first,
//! then the phone.

use std::sync::Arc;
use std::time::Duration;

use clockblock_model::time::{Clock, FakeClock};

use super::*;
use crate::db::Pool;
use crate::directory::{DEFAULT_CODE_TTL, EnrollRequest, create_user, enroll, issue_code};
use crate::testing::{self, T0};

const HOUR: i64 = 3600 * 1000;

pub(crate) struct World {
    pub(crate) pool: Pool,
    pub(crate) clock: Arc<FakeClock>,
    pub(crate) user: UserId,
    pub(crate) allow_dev: bool,
}

pub(crate) async fn world() -> World {
    let pool = testing::database().await;
    let clock = testing::clock();
    let user = {
        let db = &mut pool.get().await.unwrap();
        create_user(db, clock.now().wall, Actor::Operator, "Lucien")
            .await
            .unwrap()
            .id
    };
    World {
        pool,
        clock,
        user,
        allow_dev: false,
    }
}

impl World {
    pub(crate) async fn device(&self, user: UserId, name: &str) -> DeviceAuth {
        let db = &mut self.pool.get().await.unwrap();
        let now = self.clock.now().wall;
        let code = issue_code(db, now, Actor::Operator, user, DEFAULT_CODE_TTL)
            .await
            .unwrap();
        let req = EnrollRequest {
            code: code.code,
            name: name.into(),
            platform: "macos".into(),
            ..EnrollRequest::default()
        };
        let e = enroll(db, now, &req).await.unwrap();
        DeviceAuth {
            device: e.device,
            user: e.user,
        }
    }

    pub(crate) async fn sync(
        &self,
        who: DeviceAuth,
        req: Value,
    ) -> Result<SyncResponse, SyncError> {
        let req: SyncRequest = serde_json::from_value(req).unwrap();
        let db = &mut self.pool.get().await.unwrap();
        sync(db, self.clock.now().wall, who, self.allow_dev, req).await
    }

    pub(crate) async fn ok(&self, who: DeviceAuth, req: Value) -> SyncResponse {
        self.sync(who, req).await.unwrap()
    }
}

fn category(id: &str, matchers: &[(&str, &str)]) -> Value {
    let m: Vec<Value> = matchers
        .iter()
        .map(|(k, p)| json!({ "kind": k, "pattern": p }))
        .collect();
    json!({ "id": id, "name": id, "matchers": m })
}

fn budget(id: &str, cat: &str, limit: &str) -> Value {
    json!({ "id": id, "type": "budget",
            "spec": { "targets": [ { "category": cat } ], "limit": limit } })
}

pub(crate) fn mac_bundle() -> Value {
    json!({ "format": "clockblock.bundle/v1",
            "categories": [ category("social", &[("domain", "bsky.app")]),
                            category("news", &[("domain", "lemonde.fr")]) ],
            "rules": [ budget("social-daily", "social", "1h"),
                       budget("news-daily", "news", "20m") ] })
}

fn change(id: Uuid, def: Value) -> Value {
    let kind = if def.get("type").is_some() {
        "rule"
    } else {
        "category"
    };
    json!({ "id": id, "kind": kind, "item_id": def["id"], "def": def })
}

fn rule<'a>(r: &'a SyncResponse, id: &str) -> &'a RuleDef {
    let s = r.scope.as_ref().expect("the scope");
    s.bundle
        .rules
        .iter()
        .find(|x| x.id == id)
        .expect("the rule")
}

fn limit(r: &SyncResponse, id: &str) -> Value {
    serde_json::to_value(rule(r, id)).unwrap()["spec"]["limit"].clone()
}

fn pending(r: &SyncResponse) -> Vec<(String, i64)> {
    r.scope
        .as_ref()
        .expect("the scope")
        .pending
        .iter()
        .map(|w| (w.summary.clone(), w.effective_at_ms - T0.0))
        .collect()
}

async fn imported(w: &World) -> (DeviceAuth, SyncResponse) {
    let mac = w.device(w.user, "biggie").await;
    let r = w
        .ok(mac, json!({ "join": { "bundle": mac_bundle() } }))
        .await;
    (mac, r)
}

#[tokio::test]
async fn the_first_device_imports_its_scope() {
    let w = world().await;
    let mac = w.device(w.user, "biggie").await;
    assert!(matches!(
        w.sync(mac, json!({})).await,
        Err(SyncError::JoinRequired)
    ));

    let lineage = Uuid::new_v4();
    let join = json!({
        "bundle": mac_bundle(),
        // Waiting on the Mac: due in 2 h, and in 48 h (more than the policy).
        "pending": [
            { "kind": "rule", "item_id": "social-daily",
              "def": budget("social-daily", "social", "2h"), "effective_at_ms": T0.0 + 2 * HOUR },
            { "kind": "rule", "item_id": "news-daily",
              "def": budget("news-daily", "news", "40m"), "effective_at_ms": T0.0 + 48 * HOUR },
        ],
        "lineages": { "social-daily": lineage },
    });
    let r = w.ok(mac, json!({ "join": join })).await;
    assert_eq!((r.version, r.joined), (1, Some(JoinedAs::Import)));
    let s = r.scope.as_ref().unwrap();
    let mut sent: Bundle = serde_json::from_value(mac_bundle()).unwrap();
    sent.categories.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(s.bundle.categories, sent.categories, "by id, as on devices");
    assert_eq!(s.bundle.rules, sent.rules);
    assert_eq!(s.bundle.settings, Some(Settings::default()));
    assert_eq!(s.lineages["social-daily"], lineage);
    assert_eq!(s.lineages.len(), 2);
    assert_eq!(
        pending(&r),
        [
            ("change rule social-daily (loosen)".to_owned(), 2 * HOUR),
            ("change rule news-daily (loosen)".to_owned(), 24 * HOUR),
        ],
        "the soonest first"
    );

    // Up to date: nothing to send back. A repeated join is ignored.
    let again = w.ok(mac, json!({ "version": 1, "join": join })).await;
    assert_eq!((again.version, again.joined), (1, None));
    assert!(again.scope.is_none());
}

#[tokio::test]
async fn a_later_device_merges_without_removing() {
    let w = world().await;
    let (mac, _) = imported(&w).await;
    let phone = w.device(w.user, "pixel").await;
    let phone_bundle = json!({ "format": "clockblock.bundle/v1",
        "categories": [ category("social", &[("domain", "bsky.app"), ("app_id", "com.instagram.android")]),
                        category("news", &[("domain", "lemonde.fr")]),
                        category("video", &[("app_id", "com.google.android.youtube")]) ],
        "rules": [ budget("social-daily", "social", "30m"),
                   budget("news-daily", "news", "40m"),
                   budget("video-daily", "video", "45m") ] });
    let join = json!({
        "bundle": phone_bundle,
        "pending": [ { "kind": "rule", "item_id": "social-daily",
                       "def": budget("social-daily", "social", "2h"),
                       "effective_at_ms": T0.0 + HOUR } ],
    });
    let r = w.ok(phone, json!({ "join": join })).await;
    assert_eq!(r.joined, Some(JoinedAs::Merge));

    let s = r.scope.as_ref().unwrap();
    let social = &s
        .bundle
        .categories
        .iter()
        .find(|c| c.id.0 == "social")
        .unwrap();
    assert_eq!(social.matchers.len(), 2, "the union of both devices'");
    assert_eq!(s.bundle.categories.len(), 3);
    // Same ids, other rules (made apart): both kept, the phone's under a
    // free id. A new budget is stricter: at once. What waited on the phone
    // follows its rule and waits 24 h again.
    assert_eq!(limit(&r, "social-daily"), "1h");
    assert_eq!(limit(&r, "social-daily-2"), "30m");
    assert_eq!(limit(&r, "news-daily"), "20m");
    assert_eq!(limit(&r, "news-daily-2"), "40m");
    assert_eq!(limit(&r, "video-daily"), "45m");
    assert_eq!(
        pending(&r),
        [("change rule social-daily-2 (loosen)".to_owned(), 24 * HOUR)]
    );

    // The Mac picks the merged scope up on its next sync.
    let back = w.ok(mac, json!({ "version": 1 })).await;
    assert_eq!(back.version, r.version);
    assert_eq!(limit(&back, "social-daily-2"), "30m");
}

#[tokio::test]
async fn in_dev_mode_a_merge_applies_at_once() {
    let mut w = world().await;
    w.allow_dev = true;
    imported(&w).await;
    let phone = w.device(w.user, "pixel").await;
    let bundle = json!({ "format": "clockblock.bundle/v1",
        "categories": [ category("news", &[("domain", "lemonde.fr")]) ],
        "rules": [ budget("news-daily", "news", "40m") ] });
    let r = w
        .ok(
            phone,
            json!({ "dev_mode": true, "join": { "bundle": bundle } }),
        )
        .await;
    assert!(r.dev_mode);
    assert_eq!(limit(&r, "news-daily"), "20m", "another rule: not replaced");
    assert_eq!(limit(&r, "news-daily-2"), "40m");
    assert_eq!(limit(&r, "social-daily"), "1h", "still nothing removed");
    assert!(pending(&r).is_empty());

    // The same rule (its lineage says so), looser: at once in dev mode.
    let news = r.scope.as_ref().unwrap().lineages["news-daily"];
    let tablet = w.device(w.user, "tablet").await;
    let bundle = json!({ "format": "clockblock.bundle/v1",
        "categories": [ category("news", &[("domain", "lemonde.fr")]) ],
        "rules": [ budget("news-daily", "news", "1h") ] });
    let join = json!({ "bundle": bundle, "lineages": { "news-daily": news } });
    let r = w
        .ok(tablet, json!({ "dev_mode": true, "join": join }))
        .await;
    assert_eq!(limit(&r, "news-daily"), "1h", "looser, yet at once");
    assert_eq!(r.scope.unwrap().bundle.rules.len(), 3, "no copy");
}

#[tokio::test]
async fn clashing_rules_are_both_kept() {
    let w = world().await;
    imported(&w).await;
    let phone = w.device(w.user, "pixel").await;
    let mine = Uuid::new_v4();
    let named = |limit: &str| {
        let mut r = budget("social-daily", "social", limit);
        r["name"] = json!("Social");
        r
    };
    let social = named("45m");
    let keep = json!({ "id": "keep-chat", "type": "exception",
        "spec": { "targets": [ { "category": "social" } ],
                  "overrides": [ { "rule": "social-daily" } ] } });
    let join = json!({
        "bundle": { "format": "clockblock.bundle/v1",
                    "categories": [ category("social", &[("domain", "bsky.app")]) ],
                    "rules": [ social, keep ] },
        "lineages": { "social-daily": mine },
        "pending": [ { "kind": "rule", "item_id": "social-daily",
                       "def": named("50m"),
                       "effective_at_ms": T0.0 + HOUR } ],
    });
    let r = w.ok(phone, json!({ "join": join })).await;
    let s = r.scope.as_ref().unwrap();
    assert_eq!(rule(&r, "social-daily-2").name, "Social (pixel)");
    assert_eq!(limit(&r, "social-daily"), "1h", "the Mac's, untouched");
    // Its budget counters stay the phone's.
    assert_eq!(s.lineages["social-daily-2"], mine);
    assert_ne!(s.lineages["social-daily"], mine);
    // The phone's exception relaxed the phone's rule: it still does. A new
    // exception is looser: it waits.
    assert_eq!(
        pending(&r),
        [
            (
                "add exception rule keep-chat (loosen)".to_owned(),
                24 * HOUR
            ),
            ("change rule social-daily-2 (loosen)".to_owned(), 24 * HOUR),
        ]
    );
    let keep = s.pending.iter().find(|p| p.item_id == "keep-chat").unwrap();
    let overrides = &keep.def.as_ref().unwrap()["spec"]["overrides"];
    assert_eq!(overrides, &json!([{ "rule": "social-daily-2" }]));
    let later = s.pending.iter().find(|p| p.item_id == "social-daily-2");
    assert_eq!(
        later.unwrap().def.as_ref().unwrap()["name"],
        "Social (pixel)"
    );
}

#[tokio::test]
async fn edits_are_judged_and_due_ones_apply_lazily() {
    let w = world().await;
    let (mac, _) = imported(&w).await;
    let (c1, c2) = (Uuid::new_v4(), Uuid::new_v4());

    let r = w
        .ok(mac, json!({ "version": 1, "changes": [change(c1, budget("social-daily", "social", "30m"))] }))
        .await;
    assert_eq!(r.results, [Outcome::at(c1, Status::Applied, T0)]);
    assert_eq!((r.version, limit(&r, "social-daily")), (2, json!("30m")));

    let loosen =
        json!({ "version": 2, "changes": [change(c2, budget("social-daily", "social", "2h"))] });
    let r = w.ok(mac, loosen.clone()).await;
    let due = UnixMillis(T0.0 + 24 * HOUR);
    assert_eq!(r.results, [Outcome::at(c2, Status::Pending, due)]);
    assert_eq!(limit(&r, "social-daily"), "30m");

    // A retried sync is answered as the first time, and changes nothing.
    let retry = w
        .ok(mac, json!({ "version": 3, "changes": loosen["changes"] }))
        .await;
    assert_eq!(retry.results, [Outcome::at(c2, Status::Pending, due)]);
    assert_eq!(retry.version, 3);

    w.clock.advance(Duration::from_secs(25 * 3600));
    let later = w.ok(mac, json!({ "version": 3 })).await;
    assert_eq!(later.version, 4);
    assert_eq!(limit(&later, "social-daily"), "2h");
    assert!(pending(&later).is_empty());
}

#[tokio::test]
async fn edits_of_one_sync_are_judged_in_turn() {
    let w = world().await;
    let (mac, _) = imported(&w).await;
    let (c1, c2, c3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let r = w
        .ok(
            mac,
            json!({ "changes": [
            change(c1, budget("social-daily", "social", "30m")),
            change(c2, budget("social-daily", "social", "2h")),
            change(c3, budget("news-daily", "news", "1h")),
        ], "cancel": [c3] }),
        )
        .await;
    let due = UnixMillis(T0.0 + 24 * HOUR);
    assert_eq!(
        r.results,
        [
            Outcome::at(c1, Status::Applied, T0),
            Outcome::at(c2, Status::Pending, due),
            Outcome::at(c3, Status::Pending, due),
            Outcome::at(c3, Status::Cancelled, T0),
        ]
    );
    // The tighten holds while the loosen waits, as on a device alone.
    assert_eq!(limit(&r, "social-daily"), "30m");
    assert_eq!(
        pending(&r),
        [("change rule social-daily (loosen)".to_owned(), 24 * HOUR)]
    );
}

#[tokio::test]
async fn undoing_an_edit_withdraws_it_and_waiting_ones_cancel() {
    let w = world().await;
    let (mac, _) = imported(&w).await;
    let (c1, c2, c3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let r = w
        .ok(
            mac,
            json!({ "changes": [change(c1, budget("news-daily", "news", "1h"))] }),
        )
        .await;
    assert_eq!(pending(&r).len(), 1);
    let r = w
        .ok(
            mac,
            json!({ "changes": [change(c2, budget("news-daily", "news", "20m"))] }),
        )
        .await;
    assert_eq!(r.results, [Outcome::new(c2, Status::Unchanged)]);
    assert!(pending(&r).is_empty());

    w.ok(
        mac,
        json!({ "changes": [change(c3, budget("news-daily", "news", "1h"))] }),
    )
    .await;
    let unknown = Uuid::new_v4();
    let r = w.ok(mac, json!({ "cancel": [c3, unknown] })).await;
    assert_eq!(
        r.results,
        [
            Outcome::at(c3, Status::Cancelled, T0),
            Outcome::new(unknown, Status::NotFound)
        ]
    );
    assert!(pending(&r).is_empty());
    // A change says what became of it: c1 was withdrawn, c4 applied.
    let c4 = Uuid::new_v4();
    w.ok(
        mac,
        json!({ "changes": [change(c4, budget("news-daily", "news", "10m"))] }),
    )
    .await;
    let r = w.ok(mac, json!({ "cancel": [c1, c4] })).await;
    assert_eq!(
        r.results,
        [
            Outcome::at(c1, Status::Cancelled, UnixMillis(T0.0 + 24 * HOUR)),
            Outcome::at(c4, Status::Applied, T0)
        ]
    );
}

#[tokio::test]
async fn an_invalid_result_is_refused_whole() {
    let w = world().await;
    let (mac, _) = imported(&w).await;
    let tighten = change(Uuid::new_v4(), budget("social-daily", "social", "30m"));
    let orphan = change(Uuid::new_v4(), budget("games-daily", "games", "1h"));
    let err = w
        .sync(mac, json!({ "changes": [tighten, orphan] }))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, SyncError::Refused(m) if m.contains("unknown category games")),
        "{err}"
    );
    let r = w.ok(mac, json!({})).await;
    assert_eq!((r.version, limit(&r, "social-daily")), (1, json!("1h")));

    // Removing a category a rule still uses waits like any loosen, and is
    // refused at once.
    let gone =
        json!({ "id": Uuid::new_v4(), "kind": "category", "item_id": "news", "remove": true });
    assert!(matches!(
        w.sync(mac, json!({ "changes": [gone] })).await,
        Err(SyncError::Refused(_))
    ));

    for bad in [
        json!({ "id": Uuid::new_v4(), "kind": "rule", "item_id": "news-daily" }),
        json!({ "id": Uuid::new_v4(), "kind": "settings", "item_id": "settings", "remove": true }),
        json!({ "id": Uuid::new_v4(), "kind": "category", "item_id": "x",
                "def": { "id": "x", "preset": "social" } }),
        json!({ "id": Uuid::new_v4(), "kind": "rule", "item_id": "other",
                "def": budget("news-daily", "news", "1h") }),
    ] {
        assert!(
            matches!(
                w.sync(mac, json!({ "changes": [bad] })).await,
                Err(SyncError::Invalid(_))
            ),
            "{bad}"
        );
    }
}

#[tokio::test]
async fn dev_mode_needs_the_server_too() {
    let mut w = world().await;
    let (mac, _) = imported(&w).await;
    let c1 = Uuid::new_v4();
    let r = w
        .ok(
            mac,
            json!({ "dev_mode": true,
                          "changes": [change(c1, budget("news-daily", "news", "1h"))] }),
        )
        .await;
    assert_eq!(r.results[0].status, Status::Pending);
    assert!(!r.dev_mode);
    let r = w
        .ok(mac, json!({ "dev_mode": true, "apply_now": [c1] }))
        .await;
    assert_eq!(r.results[0].status, Status::Refused);

    w.allow_dev = true;
    let r = w.ok(mac, json!({ "apply_now": [c1] })).await;
    assert_eq!(r.results[0].status, Status::Refused, "the device's too");
    let r = w
        .ok(mac, json!({ "dev_mode": true, "apply_now": [c1] }))
        .await;
    assert_eq!(r.results, [Outcome::at(c1, Status::Applied, T0)]);
    assert!(r.dev_mode);
    assert_eq!(limit(&r, "news-daily"), "1h");
    let c2 = Uuid::new_v4();
    let r = w
        .ok(
            mac,
            json!({ "dev_mode": true,
                          "changes": [change(c2, budget("news-daily", "news", "3h"))] }),
        )
        .await;
    assert_eq!(r.results[0].status, Status::Applied);
}

#[tokio::test]
async fn change_ids_belong_to_their_account() {
    let w = world().await;
    let (mac, _) = imported(&w).await;
    let id = Uuid::new_v4();
    w.ok(
        mac,
        json!({ "changes": [change(id, budget("social-daily", "social", "30m"))] }),
    )
    .await;
    let other = {
        let db = &mut w.pool.get().await.unwrap();
        create_user(db, T0, Actor::Operator, "Sam")
            .await
            .unwrap()
            .id
    };
    let theirs = w.device(other, "sam-laptop").await;
    w.ok(theirs, json!({ "join": { "bundle": mac_bundle() } }))
        .await;
    let reused = json!({ "changes": [change(id, budget("social-daily", "social", "10m"))] });
    assert!(matches!(
        w.sync(theirs, reused).await,
        Err(SyncError::Invalid(_))
    ));
    let twice = json!({ "changes": [change(id, budget("social-daily", "social", "10m")),
                                    change(id, budget("social-daily", "social", "5m"))] });
    assert!(matches!(
        w.sync(mac, twice).await,
        Err(SyncError::Invalid(_))
    ));
}

#[tokio::test]
async fn two_first_syncs_take_turns() {
    let w = world().await;
    let (mac, phone) = (
        w.device(w.user, "biggie").await,
        w.device(w.user, "pixel").await,
    );
    let join = json!({ "join": { "bundle": mac_bundle() } });
    let (a, b) = tokio::join!(w.ok(mac, join.clone()), w.ok(phone, join));
    let mut how = [a.joined.unwrap(), b.joined.unwrap()];
    how.sort_by_key(|j| j.as_str());
    assert_eq!(how, [JoinedAs::Import, JoinedAs::Merge]);
}
