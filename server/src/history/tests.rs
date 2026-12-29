//! What two devices of one account pass each other, on a throwaway
//! database.

use clockblock_model::time::Clock;
use serde_json::Value;

use super::*;
use crate::scope::tests::{World, world};

const MIN: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;

/// A device as the server sees it, with what it keeps between requests.
struct Dev {
    who: DeviceAuth,
    log: Uuid,
    after: i64,
}

struct Two {
    w: World,
    mac: Dev,
    phone: Dev,
    limits: Limits,
}

impl World {
    async fn dev(&self, user: UserId, name: &str) -> Dev {
        Dev {
            who: self.device(user, name).await,
            log: Uuid::new_v4(),
            after: 0,
        }
    }

    fn ms(&self) -> i64 {
        self.clock.now().wall.0
    }

    async fn try_history(
        &self,
        limits: &Limits,
        dev: &Dev,
        mut req: Value,
    ) -> Result<Answer, HistoryError> {
        req["log"] = json!(dev.log);
        if req.get("after").is_none() {
            req["after"] = json!(dev.after);
        }
        let req = serde_json::from_value(req).unwrap();
        let db = &mut self.pool.get().await.unwrap();
        exchange(db, self.clock.now().wall, dev.who, limits, req).await
    }

    async fn count(&self, table: &str) -> i64 {
        let db = self.pool.get().await.unwrap();
        let sql = format!("SELECT count(*) FROM {table}");
        db.query_one(&sql, &[]).await.unwrap().get(0)
    }
}

async fn asked(yes: bool) -> Two {
    let w = world().await;
    let mac = w.dev(w.user, "biggie").await;
    let phone = w.dev(w.user, "tupac").await;
    let mut t = Two {
        w,
        mac,
        phone,
        limits: Limits::default(),
    };
    if yes {
        t.mac(json!({ "configure": {} })).await;
        t.phone(json!({})).await;
    }
    t
}

async fn two() -> Two {
    asked(true).await
}

impl Two {
    async fn mac(&mut self, req: Value) -> Answer {
        let r = self.w.try_history(&self.limits, &self.mac, req).await;
        let r = r.unwrap();
        self.mac.after = r.next;
        r
    }

    async fn phone(&mut self, req: Value) -> Answer {
        let r = self.w.try_history(&self.limits, &self.phone, req).await;
        let r = r.unwrap();
        self.phone.after = r.next;
        r
    }

    /// On `host` from `from` to `to`, in minutes before now.
    fn on(&self, id: i64, host: &str, from: i64, to: i64) -> Value {
        let now = self.w.ms();
        json!({ "id": id, "source": "zen", "start_ms": now - from * MIN,
                "end_ms": now - to * MIN, "offset_secs": 7200, "kind": "domain",
                "host": host, "title": format!("{host} says"),
                "url": format!("https://{host}/page") })
    }

    fn deleted(&self, from: i64, to: i64) -> Value {
        let now = self.w.ms();
        json!({ "id": Uuid::new_v4(), "from_ms": now - from * MIN, "to_ms": now - to * MIN })
    }

    /// `(site, from, to, with a title)`, in minutes before now.
    fn got(&self, r: &Answer) -> Vec<(String, i64, i64, bool)> {
        let ago = |t: i64| (self.w.ms() - t) / MIN;
        let mut got: Vec<_> = r
            .stretches
            .iter()
            .map(|s| {
                let s = &s.stretch;
                let what = split_what(&s.what).1.to_owned();
                (what, ago(s.start_ms), ago(s.end_ms), s.title.is_some())
            })
            .collect();
        got.sort_by_key(|(_, from, ..)| -from);
        got
    }

    /// All a device that has nothing yet would get.
    async fn everything(&mut self) -> Vec<(String, i64, i64, bool)> {
        let new = self.w.dev(self.w.user, "new").await;
        let r = self.w.try_history(&self.limits, &new, json!({})).await;
        self.got(&r.unwrap())
    }
}

fn got(what: &str, from: i64, to: i64) -> (String, i64, i64, bool) {
    (what.into(), from, to, true)
}

#[tokio::test]
async fn nothing_is_kept_before_the_yes() {
    let mut t = asked(false).await;
    let s = t.on(1, "a.org", 10, 5);
    let r = t.mac(json!({ "stretches": [s] })).await;
    assert_eq!((r.status.detail, r.status.kept), (None, Keep::Off));
    assert_eq!(t.w.count("history_stretches").await, 0);
    assert_eq!(t.w.count("history_logs").await, 0);

    let s = t.on(1, "a.org", 10, 5);
    let r = t
        .mac(json!({ "configure": { "titles": false }, "stretches": [s] }))
        .await;
    assert_eq!(
        (r.status.detail, r.status.titles, r.status.kept),
        (Some(Keep::Forever), false, Keep::Forever)
    );
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [("a.org".into(), 10, 5, false)]);
    assert_eq!(r.stretches[0].log, t.mac.log);
    let names: Vec<_> = r.logs.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["biggie", "tupac"]);
}

#[tokio::test]
async fn devices_get_what_the_others_did_once() {
    let mut t = two().await;
    let s = t.on(1, "a.org", 10, 5);
    let r = t.mac(json!({ "stretches": [s] })).await;
    assert!(r.stretches.is_empty(), "not its own");
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [got("a.org", 10, 5)]);
    assert!(t.phone(json!({})).await.stretches.is_empty(), "only once");

    // It went on. A retry, and an older state arriving late, change nothing.
    let longer = t.on(1, "a.org", 10, 2);
    t.mac(json!({ "stretches": [longer] })).await;
    for to in [2, 5] {
        let again = t.on(1, "a.org", 10, to);
        t.mac(json!({ "stretches": [again] })).await;
    }
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [got("a.org", 10, 2)]);
    // Lost on the way: asked for again, answered again.
    t.phone.after = 0;
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [got("a.org", 10, 2)]);
}

#[tokio::test]
async fn a_long_history_comes_in_pages() {
    let mut t = two().await;
    let all: Vec<Value> = (0..2500)
        .map(|i| t.on(i, "a.org", 5000 - i, 4999 - i))
        .collect();
    for part in all.chunks(MAX_STRETCHES) {
        t.mac(json!({ "stretches": part })).await;
    }
    let mut seen = std::collections::HashSet::new();
    let mut pages = Vec::new();
    loop {
        let r = t.phone(json!({})).await;
        pages.push(r.stretches.len());
        seen.extend(r.stretches.iter().map(|s| s.stretch.id));
        if !r.more {
            assert_eq!(r.next, r.status.version);
            break;
        }
    }
    assert_eq!((pages, seen.len()), (vec![1000, 1000, 500], 2500));

    // Only as far back as the device keeps it.
    t.phone.after = 0;
    let since = t.w.ms() - 2600 * MIN;
    let r = t.phone(json!({ "since_ms": since })).await;
    assert_eq!((r.stretches.len(), r.more), (100, false));

    let many: Vec<Value> = (0..=MAX_STRETCHES as i64)
        .map(|i| t.on(i, "a.org", 2, 1))
        .collect();
    let r =
        t.w.try_history(&t.limits, &t.mac, json!({ "stretches": many }));
    assert!(matches!(r.await, Err(HistoryError::Invalid(_))));
}

#[tokio::test]
async fn deleting_reaches_every_device_and_stays() {
    let mut t = two().await;
    let day = [t.on(1, "a.org", 60, 40), t.on(2, "b.org", 40, 10)];
    t.mac(json!({ "stretches": day })).await;
    t.phone(json!({})).await;

    // The phone deletes half an hour of every device.
    let f = t.deleted(50, 20);
    t.phone(json!({ "forget": [f] })).await;
    let left = [got("a.org", 60, 50), got("b.org", 20, 10)];
    assert_eq!(t.everything().await, left);

    // The Mac hasn't heard, and sends the old ones once more.
    let day = [t.on(1, "a.org", 60, 40), t.on(2, "b.org", 40, 9)];
    let r = t.mac(json!({ "stretches": day })).await;
    assert_eq!(r.forget.len(), 1);
    assert_eq!(json!(r.forget[0].id), f["id"]);
    let left = [got("a.org", 60, 50), got("b.org", 20, 9)];
    assert_eq!(t.everything().await, left);
    // A repeated deletion is the same one.
    t.phone(json!({ "forget": [f] })).await;
    assert_eq!(t.everything().await, left);
}

#[tokio::test]
async fn a_deletion_is_forgotten_once_all_have_heard() {
    let mut t = two().await;
    let f = t.deleted(50, 20);
    t.phone(json!({ "forget": [f] })).await;
    t.phone(json!({})).await;
    assert_eq!(t.w.count("history_forgets").await, 1);
    t.mac(json!({})).await;
    assert_eq!(t.w.count("history_forgets").await, 1, "told, not yet kept");
    t.mac(json!({})).await;
    assert_eq!(t.w.count("history_forgets").await, 0);
    // The audit doesn't say what it was.
    let db = t.w.pool.get().await.unwrap();
    let row = db
        .query_one(
            "SELECT details::text FROM audit_log WHERE action = 'history.delete'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), r#"{"titles_only": false}"#);
}

#[tokio::test]
async fn a_revoked_device_holds_nothing_up() {
    let mut t = two().await;
    let f = t.deleted(50, 20);
    t.phone(json!({ "forget": [f] })).await;
    let db = &mut t.w.pool.get().await.unwrap();
    let now = t.w.clock.now().wall;
    crate::directory::revoke_device(db, now, Actor::Operator, t.mac.who.device)
        .await
        .unwrap();
    t.phone(json!({})).await;
    assert_eq!(t.w.count("history_forgets").await, 0);
}

#[tokio::test]
async fn a_device_that_joins_later_keeps_its_own_past() {
    let mut t = two().await;
    let all = json!({ "id": Uuid::new_v4(), "from_ms": 0, "to_ms": t.w.ms() });
    t.phone(json!({ "forget": [all] })).await;
    let nas = t.w.dev(t.w.user, "nas").await;
    let old = json!({ "stretches": [t.on(1, "a.org", 60, 40)] });
    let r = t.w.try_history(&t.limits, &nas, old).await.unwrap();
    assert!(r.forget.is_empty(), "deleted before it was there");
    assert_eq!(t.everything().await, [got("a.org", 60, 40)]);
}

#[tokio::test]
async fn what_to_delete_can_be_less() {
    let mut t = two().await;
    let day = [t.on(1, "a.org", 60, 40), t.on(2, "b.org", 40, 10)];
    t.mac(json!({ "stretches": day })).await;
    let own = t.on(1, "a.org", 60, 40);
    t.phone(json!({ "stretches": [own] })).await;

    // The titles in the middle of a stretch.
    let mut f = t.deleted(30, 20);
    f["titles_only"] = json!(true);
    t.phone(json!({ "forget": [f] })).await;
    let r = t.phone(json!({ "after": 0 })).await;
    let bare = |what: &str, from, to| (what.to_owned(), from, to, false);
    assert_eq!(
        t.got(&r),
        [
            got("a.org", 60, 40),
            got("b.org", 40, 30),
            bare("b.org", 30, 20),
            got("b.org", 20, 10)
        ]
    );
    // One site, on one device.
    let mut f = t.deleted(100, 0);
    f["kind"] = Value::Null;
    f["target"] = json!({ "kind": "domain", "host": "a.org" });
    f["log"] = json!(t.phone.log);
    t.phone(json!({ "forget": [f] })).await;
    let all = t.everything().await;
    let of_a = all.iter().filter(|(what, ..)| what == "a.org").count();
    assert_eq!((all.len(), of_a), (4, 1), "the Mac's is still there");
}

#[tokio::test]
async fn deleting_never_reaches_into_the_future() {
    let mut t = two().await;
    let f = json!({ "id": Uuid::new_v4(), "from_ms": 0, "to_ms": i64::MAX });
    let r = t.phone(json!({ "forget": [f] })).await;
    assert_eq!(r.forget[0].to_ms, t.w.ms());
    t.w.clock.advance(Duration::from_secs(600));
    let s = t.on(1, "a.org", 5, 1);
    t.mac(json!({ "stretches": [s] })).await;
    assert_eq!(t.everything().await, [got("a.org", 5, 1)]);
}

#[tokio::test]
async fn accounts_do_not_see_each_other() {
    let mut t = two().await;
    let s = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [s] })).await;
    let sam = {
        let db = &mut t.w.pool.get().await.unwrap();
        crate::directory::create_user(db, t.w.clock.now().wall, Actor::Operator, "Sam")
            .await
            .unwrap()
            .id
    };
    let mut nas = t.w.dev(sam, "nas").await;
    // Even with the same log, the same ids and a deletion of everything.
    nas.log = t.mac.log;
    let all = json!({ "id": Uuid::new_v4(), "from_ms": 0, "to_ms": t.w.ms() });
    let req = json!({ "configure": {}, "forget": [all], "stretches": [t.on(1, "c.org", 6, 4)] });
    let r = t.w.try_history(&t.limits, &nas, req).await.unwrap();
    assert!(r.stretches.is_empty());
    assert_eq!(r.logs.len(), 1);
    assert_eq!(t.everything().await, [got("a.org", 60, 40)]);
}

#[tokio::test]
async fn an_installation_that_enrolls_again_stays_one() {
    let mut t = two().await;
    let s = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [s] })).await;
    t.mac.who = t.w.device(t.w.user, "biggie again").await;
    let s = t.on(1, "a.org", 60, 40);
    let r = t.mac(json!({ "stretches": [s], "after": 0 })).await;
    assert!(r.stretches.is_empty(), "still its own");
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [got("a.org", 60, 40)]);
    let names: Vec<_> = r.logs.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["biggie again", "tupac"]);
}

#[tokio::test]
async fn what_can_not_be_true_is_left_out() {
    let mut t = two().await;
    let with = |id: i64, k: &str, v: Value| {
        let mut s = t.on(id, "a.org", 10, 5);
        s[k] = v;
        s
    };
    let now = t.w.ms();
    let sent = json!([
        with(1, "end_ms", json!(now - 10 * MIN)),
        with(2, "end_ms", json!(now + 5 * MIN)),
        with(3, "start_ms", json!(now - 13 * 60 * MIN)),
        with(4, "start_ms", json!(-1)),
        with(5, "offset_secs", json!(1_000_000)),
        with(6, "title", json!(format!("a\0b{}", "é".repeat(2000)))),
        // Twice in one request: the longer one.
        with(7, "end_ms", json!(now - 4 * MIN)),
        with(7, "end_ms", json!(now - 6 * MIN)),
    ]);
    t.mac(json!({ "stretches": sent })).await;
    let r = t.phone(json!({})).await;
    let mut ids: Vec<_> = r
        .stretches
        .iter()
        .map(|s| (s.stretch.id, (now - s.stretch.end_ms) / MIN))
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, [(6, 5), (7, 4)]);
    let long = r.stretches.iter().find(|s| s.stretch.id == 6).unwrap();
    let title = long.stretch.title.as_deref().unwrap();
    assert!(title.starts_with("abé"));
    assert_eq!(title.chars().count(), TITLE_CHARS);
}

#[tokio::test]
async fn names_of_apps_travel_and_go_with_them() {
    let mut t = two().await;
    let mut s = t.on(1, "a.org", 60, 40);
    s["kind"] = json!("app");
    s["platform_id"] = json!("com.example.mail");
    s["name"] = json!("Mail");
    t.mac(json!({ "stretches": [s] })).await;
    let r = t.phone(json!({})).await;
    assert_eq!(r.stretches[0].stretch.name.as_deref(), Some("Mail"));
    let f = t.deleted(100, 0);
    t.phone(json!({ "forget": [f] })).await;
    assert_eq!(t.w.count("history_apps").await, 0);
}

impl Two {
    async fn prune(&self) -> u64 {
        let db = &mut self.w.pool.get().await.unwrap();
        prune(db, self.w.clock.now().wall, &self.limits)
            .await
            .unwrap()
    }

    fn wait(&self, hours: u64) {
        self.w.clock.advance(Duration::from_secs(hours * 3600));
    }
}

#[tokio::test]
async fn a_shorter_limit_deletes_a_day_later() {
    let mut t = two().await;
    let old = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [old] })).await;
    let day = t.w.ms();
    t.wait(24 * 9);
    let new = t.on(2, "b.org", 60, 40);
    t.mac(json!({ "stretches": [new] })).await;
    assert_eq!(t.prune().await, 0);

    let r = t.mac(json!({ "configure": { "detail": "7d" } })).await;
    assert_eq!(r.status.kept, Keep::Forever);
    assert_eq!(r.status.shortens_at_ms, Some(t.w.ms() + DAY_MS));
    t.wait(23);
    assert_eq!(t.prune().await, 0);
    // Put back in time, and shortened once more: another day.
    t.mac(json!({ "configure": { "detail": "forever" } })).await;
    t.mac(json!({ "configure": { "detail": "7d" } })).await;
    t.wait(2);
    assert_eq!(t.prune().await, 0);
    t.wait(23);
    assert_eq!(t.prune().await, 1);
    let r = t.mac(json!({})).await;
    assert_eq!(
        (r.status.kept, r.status.shortens_at_ms),
        (Keep::Days(7), None)
    );
    // Sent once more by a device that keeps a year: not wanted.
    let ago = (t.w.ms() - day) / MIN;
    let old = t.on(1, "a.org", 60 + ago, 40 + ago);
    t.mac(json!({ "stretches": [old] })).await;
    assert_eq!(t.w.count("history_stretches").await, 1);
}

#[tokio::test]
async fn turning_it_off_stops_at_once_and_deletes_a_day_later() {
    let mut t = two().await;
    let s = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [s] })).await;
    let on = t.mac(json!({})).await.status;
    t.phone(json!({ "configure": { "detail": "off" } })).await;
    let s = t.on(2, "b.org", 30, 20);
    let r = t.mac(json!({ "stretches": [s] })).await;
    assert_eq!(r.status.detail, Some(Keep::Off));
    assert_eq!(t.w.count("history_stretches").await, 1, "nothing new");
    let r = t.phone(json!({ "after": 0 })).await;
    assert!(r.stretches.is_empty());

    // On again: devices send again what was turned away.
    let r = t.mac(json!({ "configure": { "detail": "forever" } })).await;
    assert_ne!(r.status.epoch, on.epoch);
    assert_eq!(t.everything().await, [got("a.org", 60, 40)]);

    t.phone(json!({ "configure": { "detail": "off" } })).await;
    t.wait(25);
    assert_eq!(t.prune().await, 1);
    assert_eq!(t.phone(json!({})).await.status.kept, Keep::Off);
}

#[tokio::test]
async fn the_admins_limit_waits_a_week() {
    let mut t = two().await;
    let s = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [s] })).await;
    t.wait(24 * 30);
    t.limits.max_detail = Keep::Days(14);
    assert_eq!(t.prune().await, 0);
    let r = t.mac(json!({})).await;
    assert_eq!(
        r.status.detail,
        Some(Keep::Forever),
        "still the user's choice"
    );
    assert_eq!(r.status.max_detail, Keep::Days(14));
    assert_eq!(r.status.shortens_at_ms, Some(t.w.ms() + 7 * DAY_MS));
    t.wait(24 * 6);
    assert_eq!(t.prune().await, 0);
    t.wait(25);
    assert_eq!(t.prune().await, 1);

    t.limits.titles = false;
    let s = t.on(2, "b.org", 30, 20);
    let r = t.mac(json!({ "stretches": [s] })).await;
    assert!(r.status.titles && !r.status.titles_allowed);
    assert_eq!(t.everything().await, [("b.org".into(), 30, 20, false)]);
}

#[tokio::test]
async fn titles_turned_on_later_are_filled_in() {
    let mut t = two().await;
    t.mac(json!({ "configure": { "titles": false } })).await;
    let s = t.on(1, "a.org", 60, 40);
    let before = t.mac(json!({ "stretches": [s] })).await.status.epoch;
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [("a.org".into(), 60, 40, false)]);
    let r = t.mac(json!({ "configure": { "titles": true } })).await;
    assert_ne!(r.status.epoch, before, "send again");
    let s = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [s] })).await;
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [got("a.org", 60, 40)]);
}

#[tokio::test]
async fn a_restored_database_is_filled_again() {
    let mut t = two().await;
    let s = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [s] })).await;
    let before = t.phone(json!({})).await;
    let db = t.w.pool.get().await.unwrap();
    db.batch_execute("DELETE FROM history_stretches; UPDATE history_accounts SET version = 1")
        .await
        .unwrap();
    drop(db);
    t.phone.after = before.next + 500;
    let r = t.phone(json!({})).await;
    assert_ne!(r.status.epoch, before.status.epoch, "send again");
    let s = t.on(1, "a.org", 60, 40);
    t.mac(json!({ "stretches": [s] })).await;
    let r = t.phone(json!({})).await;
    assert_eq!(t.got(&r), [got("a.org", 60, 40)]);
}

#[tokio::test]
async fn every_sync_says_how_things_stand() {
    let t = two().await;
    let db = t.w.pool.get().await.unwrap();
    let s = status(&**db, t.w.user, &t.limits).await.unwrap();
    assert_eq!(s.detail, Some(Keep::Forever));
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["max_detail"], "forever");
    let nobody = status(&**db, UserId(Uuid::new_v4()), &t.limits).await;
    assert_eq!(nobody.unwrap().detail, None);
}

impl Two {
    /// Nobody there from `from` to `to`, in minutes before now.
    fn away(&self, id: i64, reason: &str, from: i64, to: i64) -> Value {
        let now = self.w.ms();
        json!({ "id": id, "source": "macos", "start_ms": now - from * MIN,
                "end_ms": now - to * MIN, "offset_secs": 7200, "kind": "away",
                "reason": reason })
    }
}

#[tokio::test]
async fn time_away_goes_to_those_that_know_of_it() {
    let mut t = two().await;
    let day = [
        t.on(1, "a.org", 60, 30),
        t.away(2, "no_input", 50, 40),
        // Not away: too short.
        t.away(3, "no_input", 36, 34),
        // The screen went off by itself.
        t.away(4, "no_input", 32, 30),
        t.away(5, "screen_off", 30, 20),
        t.on(6, "b.org", 20, 10),
    ];
    let r = t.mac(json!({ "away": true, "stretches": day })).await;
    assert!(r.status.away);

    let all = t.phone(json!({ "away": true, "after": 0 })).await;
    let away = |what: &str, from, to| (what.to_owned(), from, to, false);
    assert_eq!(
        t.got(&all),
        [
            got("a.org", 60, 30),
            away("no_input", 50, 40),
            away("no_input", 36, 34),
            away("no_input", 32, 30),
            away("screen_off", 30, 20),
            got("b.org", 20, 10),
        ]
    );
    // One that takes everything as use gets what was use.
    let old = t.phone(json!({ "after": 0 })).await;
    let there = [
        got("a.org", 60, 50),
        got("a.org", 40, 32),
        got("b.org", 20, 10),
    ];
    assert_eq!(t.got(&old), there);
    assert_eq!((old.next, old.more), (all.next, false));

    // It is deleted with the rest, but not with a site or the titles.
    let mut site = t.deleted(100, 0);
    site["target"] = json!({ "kind": "domain", "host": "a.org" });
    let mut titles = t.deleted(100, 0);
    titles["titles_only"] = json!(true);
    t.phone(json!({ "forget": [site, titles] })).await;
    assert_eq!(t.w.count("history_stretches WHERE kind = 'away'").await, 4);
    let f = t.deleted(45, 25);
    t.phone(json!({ "forget": [f] })).await;
    let all = t.phone(json!({ "away": true, "after": 0 })).await;
    assert_eq!(
        t.got(&all)[..2],
        [away("no_input", 50, 45), away("screen_off", 25, 20)]
    );
}

#[tokio::test]
async fn time_away_says_nothing_else() {
    let mut t = two().await;
    let mut a = t.away(1, "locked", 30, 20);
    a["title"] = json!("a title");
    a["url"] = json!("https://a.org");
    a["name"] = json!("An app");
    t.mac(json!({ "away": true, "stretches": [a] })).await;
    let r = t.phone(json!({ "away": true })).await;
    let s = &r.stretches[0].stretch;
    assert_eq!((&s.name, &s.title, &s.url), (&None, &None, &None));
    assert_eq!(t.w.count("history_apps").await, 0);
}
