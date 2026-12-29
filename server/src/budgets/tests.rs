//! What devices count toward one budget, through `sync` on a throwaway
//! database.

use std::time::Duration;

use clockblock_model::time::Clock;
use serde_json::Value;

use super::*;
use crate::scope::SyncResponse;
use crate::scope::tests::{World, mac_bundle, world};

const MIN: i64 = 60_000;

/// Two devices of one account, both joined, and the budget's lineage.
struct Two {
    w: World,
    mac: DeviceAuth,
    phone: DeviceAuth,
    social: Uuid,
    today: i32,
}

async fn two() -> Two {
    let w = world().await;
    let mac = w.device(w.user, "biggie").await;
    let phone = w.device(w.user, "tupac").await;
    let r = w
        .ok(mac, json!({ "join": { "bundle": mac_bundle() } }))
        .await;
    let social = r.scope.unwrap().lineages["social-daily"];
    w.ok(phone, json!({ "join": { "bundle": mac_bundle() } }))
        .await;
    let today = w.clock.now().wall.0.div_euclid(DAY_MS) as i32;
    Two {
        w,
        mac,
        phone,
        social,
        today,
    }
}

impl Two {
    /// Minutes counted, `(from, to)` in minutes before now.
    fn usage(&self, minutes: i64, at: &[(i64, i64)]) -> Value {
        let now = self.w.clock.now().wall.0;
        let spans: Vec<[i64; 2]> = at
            .iter()
            .map(|(a, b)| [now - a * MIN, now - b * MIN])
            .collect();
        json!({ "lineage": self.social, "window_day": self.today,
                "used_ms": minutes * MIN, "spans": spans })
    }

    async fn send(&self, who: DeviceAuth, usage: Value) -> SyncResponse {
        self.w.ok(who, json!({ "usage": [usage] })).await
    }
}

/// `(this device, together, generation)`, in minutes.
fn told(r: &SyncResponse) -> (u64, u64, i64) {
    let [u] = r.usage.as_slice() else {
        panic!("one window: {:?}", r.usage)
    };
    (u.used_ms / 60_000, u.combined_ms / 60_000, u.generation)
}

#[tokio::test]
async fn devices_add_up_and_time_at_once_counts_once() {
    let t = two().await;
    let mac = t.usage(40, &[(100, 60)]);
    assert_eq!(told(&t.send(t.mac, mac.clone()).await), (40, 40, 0));
    // Ten minutes at the same time as the Mac, ten after.
    let phone = t.usage(20, &[(70, 50)]);
    assert_eq!(told(&t.send(t.phone, phone).await), (20, 50, 0));
    // A retry changes nothing; nor does an older state arriving late.
    assert_eq!(told(&t.send(t.mac, mac).await), (40, 50, 0));
    let older = t.usage(5, &[(100, 95)]);
    assert_eq!(told(&t.send(t.mac, older).await), (40, 50, 0));
    // Nothing new: no spans needed.
    let mut same = t.usage(40, &[]);
    same.as_object_mut().unwrap().remove("spans");
    assert_eq!(told(&t.send(t.mac, same).await), (40, 50, 0));
}

#[tokio::test]
async fn counting_leaves_the_rules_version_alone() {
    let t = two().await;
    let v = t.send(t.mac, t.usage(1, &[(1, 0)])).await.version;
    let r =
        t.w.ok(
            t.mac,
            json!({ "version": v, "usage": [t.usage(2, &[(2, 0)])] }),
        )
        .await;
    assert_eq!(r.version, v);
    assert!(r.scope.is_none());
}

#[tokio::test]
async fn what_can_not_be_true_is_left_out() {
    let t = two().await;
    let with = |k: &str, v: Value| {
        let mut u = t.usage(1, &[(1, 0)]);
        u[k] = v;
        u
    };
    let bad = [
        with("lineage", json!(Uuid::new_v4())),
        with("window_day", json!(t.today + 3)),
        with("window_day", json!(t.today - KEEP_DAYS - 1)),
        with("window_day", json!(i32::MIN)),
        with("window_hour", json!(24)),
        // An hour of tomorrow.
        {
            let mut u = with("window_day", json!(t.today + 1));
            u["window_hour"] = json!(23);
            u
        },
        // More than has passed since the window started.
        with("used_ms", json!(48 * 60 * MIN)),
        with("used_ms", json!(u64::MAX)),
    ];
    let good = t.usage(3, &[(3, 0)]);
    for b in bad {
        let r = t.w.ok(t.mac, json!({ "usage": [b, good] })).await;
        assert_eq!(told(&r), (3, 3, 0), "only the good one");
    }
    // Spans in the future are cut; the time still counts.
    let r = t
        .send(t.phone, with("spans", json!([[0, i64::MAX], [5, 1]])))
        .await;
    assert_eq!(told(&r).0, 1);
    // Malformed ones are an error.
    let sent = json!({ "usage": [{ "lineage": t.social, "window_day": 0, "used_ms": -1 }] });
    assert!(serde_json::from_value::<crate::scope::SyncRequest>(sent).is_err());
}

#[tokio::test]
async fn accounts_do_not_see_each_other() {
    let t = two().await;
    t.send(t.mac, t.usage(40, &[(40, 0)])).await;
    let other = {
        let db = &mut t.w.pool.get().await.unwrap();
        crate::directory::create_user(db, t.w.clock.now().wall, Actor::Operator, "Sam")
            .await
            .unwrap()
            .id
    };
    let sam = t.w.device(other, "nas").await;
    let r =
        t.w.ok(
            sam,
            json!({ "join": { "bundle": mac_bundle() }, "usage": [t.usage(9, &[(9, 0)])] }),
        )
        .await;
    assert!(r.usage.is_empty(), "not Sam's budget: {:?}", r.usage);
    let r = t.send(t.phone, t.usage(0, &[])).await;
    assert_eq!(told(&r), (0, 40, 0));
}

#[tokio::test]
async fn a_reset_drops_what_every_device_counted() {
    let mut t = two().await;
    t.send(t.mac, t.usage(40, &[(40, 0)])).await;
    t.send(t.phone, t.usage(20, &[(60, 40)])).await;
    let reset = json!({ "dev_mode": true, "usage": [t.usage(0, &[])],
        "reset_usage": [{ "lineage": t.social, "window_day": t.today }] });

    // Not in dev mode: the time stands, and the device is told.
    assert_eq!(told(&t.w.ok(t.mac, reset.clone()).await), (40, 60, 0));

    t.w.allow_dev = true;
    assert_eq!(told(&t.w.ok(t.mac, reset).await), (0, 0, 1));
    // The phone has not heard: its old count is dropped.
    assert_eq!(
        told(&t.send(t.phone, t.usage(25, &[(65, 40)])).await),
        (0, 0, 1)
    );
    let mut after = t.usage(2, &[(2, 0)]);
    after["generation"] = json!(1);
    assert_eq!(told(&t.send(t.phone, after).await), (2, 2, 1));
}

#[tokio::test]
async fn hours_are_counted_apart() {
    let mut t = two().await;
    let at = |hour: u8, used: i64| {
        let mut u = t.usage(used, &[(used, 0)]);
        u["window_day"] = json!(t.today - 1);
        u["window_hour"] = json!(hour);
        u
    };
    let (nine, ten, day) = (at(9, 5), at(10, 7), t.usage(12, &[(12, 0)]));
    let r =
        t.w.ok(t.mac, json!({ "usage": [nine.clone(), ten, day.clone()] }))
            .await;
    let got: Vec<_> = r
        .usage
        .iter()
        .map(|u| (u.window.window_hour, u.combined_ms / MIN as u64))
        .collect();
    assert_eq!(got, [(Some(9), 5), (Some(10), 7), (None, 12)]);
    // The phone's nine o'clock adds to the Mac's, and to nothing else.
    let mut u = at(9, 3);
    u["spans"] = json!([]);
    assert_eq!(told(&t.send(t.phone, u).await), (3, 8, 0));

    // A reset is of one hour too.
    t.w.allow_dev = true;
    let reset = json!({ "dev_mode": true, "usage": [nine, day], "reset_usage": [
        { "lineage": t.social, "window_day": t.today - 1, "window_hour": 9 } ] });
    let r = t.w.ok(t.mac, reset).await;
    assert_eq!((r.usage[0].generation, r.usage[0].combined_ms), (1, 0));
    assert_eq!(
        (r.usage[1].generation, r.usage[1].combined_ms),
        (0, 12 * MIN as u64)
    );
}

#[tokio::test]
async fn old_windows_go_away() {
    let t = two().await;
    t.send(t.mac, t.usage(5, &[(5, 0)])).await;
    let rows = async || -> i64 {
        let db = t.w.pool.get().await.unwrap();
        db.query_one("SELECT count(*) FROM usage_counters", &[])
            .await
            .unwrap()
            .get(0)
    };
    assert_eq!(rows().await, 1);
    t.w.clock
        .advance(Duration::from_secs(86_400 * (KEEP_DAYS as u64 + 1)));
    let mut next = t.usage(1, &[(1, 0)]);
    next["window_day"] = json!(t.today + KEEP_DAYS + 1);
    t.send(t.mac, next).await;
    assert_eq!(rows().await, 1, "only the new one");
}
