//! Combined budgets ([budgets.md §2](../../docs/budgets.md#2-counters),
//! [ADR 0042](../../docs/adr/0042-combined-budgets.md)): what each device
//! counted toward each budget window, and what that makes together.
//!
//! Devices send their counters whole, so merging is all there is to it
//! ([`clockblock_model::usage`]). The caller holds the account's lock.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use clockblock_model::ids::LineageId;
use clockblock_model::rules::RuleDef;
use clockblock_model::time::UnixMillis;
use clockblock_model::usage::{Counter, MAX_SPANS, Spans, combined};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_postgres::GenericClient;
use uuid::Uuid;

use crate::audit::{self, Actor};
use crate::auth::DeviceAuth;
use crate::db::{DbError, sql_time};

/// Days a window is kept after the day it started on: a week, then 8 days
/// for a device that was offline when it ended.
pub const KEEP_DAYS: i32 = 16;

const DAY_MS: i64 = 86_400_000;

/// How far ahead of the server's clock a device may be.
const CLOCK_SLACK_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WindowKey {
    /// The budget's lineage.
    pub lineage: Uuid,
    /// The local day the window starts on, as days since 1970-01-01.
    pub window_day: i32,
    /// For a window of an hour, the hour it starts at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_hour: Option<u8>,
}

impl WindowKey {
    fn sound(&self) -> bool {
        self.window_hour.is_none_or(|h| h < 24)
    }

    /// `window_hour` as the database has it.
    fn sql_hour(&self) -> i16 {
        self.window_hour.map_or(-1, i16::from)
    }
}

/// A device's counter for one window.
#[derive(Debug, Clone, Deserialize)]
pub struct SentUsage {
    #[serde(flatten)]
    pub window: WindowKey,
    /// The last one the server told this device; 0 at first.
    #[serde(default)]
    pub generation: i64,
    pub used_ms: u64,
    /// When it was counted; left out if unchanged since the last answer.
    #[serde(default)]
    pub spans: Option<Spans>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsageTotal {
    #[serde(flatten)]
    pub window: WindowKey,
    pub generation: i64,
    /// What the server holds for this device.
    pub used_ms: u64,
    /// All of the account's devices together.
    pub combined_ms: u64,
}

fn ms(d: Duration) -> u64 {
    d.as_millis() as u64
}

fn flat(s: &Spans) -> Vec<i64> {
    Vec::from(s.clone())
        .into_iter()
        .flat_map(|(a, b)| [a, b])
        .collect()
}

fn unflat(v: &[i64]) -> Spans {
    v.chunks_exact(2)
        .map(|p| (p[0], p[1]))
        .collect::<Vec<_>>()
        .into()
}

/// The counter as sent, if it can be true: a window that is open or closed
/// lately, and no more time than has passed since it started.
fn plausible(e: &SentUsage, now: UnixMillis) -> Option<Counter> {
    let today = now.0.div_euclid(DAY_MS) as i32;
    if !(today - KEEP_DAYS..=today + 1).contains(&e.window.window_day) || !e.window.sound() {
        return None;
    }
    // Local days start up to 14 hours before the UTC day.
    let hour = i64::from(e.window.window_hour.unwrap_or(0));
    let start = i64::from(e.window.window_day) * DAY_MS + (hour - 14) * 3_600_000;
    let used = Duration::from_millis(e.used_ms);
    if used > Duration::from_millis((now.0 + CLOCK_SLACK_MS - start).max(0) as u64) {
        return None;
    }
    let mut spans = e.spans.clone().unwrap_or_default();
    // Time that hasn't come yet can't have been counted elsewhere either.
    spans.clip(start, now.0 + CLOCK_SLACK_MS);
    Some(Counter { used, spans })
}

/// Takes in a device's counters and answers with the combined time of the
/// same windows. Windows of unknown budgets, and counters that can't be
/// true, are left out of the answer. `resets` put windows back to zero, if
/// `dev`.
pub async fn exchange(
    db: &impl GenericClient,
    now: UnixMillis,
    who: DeviceAuth,
    dev: bool,
    sent: &[SentUsage],
    resets: &[WindowKey],
) -> Result<Vec<UsageTotal>, DbError> {
    if sent.is_empty() && (resets.is_empty() || !dev) {
        return Ok(Vec::new());
    }
    // A rule that counts something other than time has a counter of its own.
    let known: HashSet<Uuid> = db
        .query(
            "SELECT l.lineage, i.def FROM rule_lineages l LEFT JOIN scope_items i \
             ON i.user_id = l.user_id AND i.kind = 'rule' AND i.item_id = l.rule_id \
             WHERE l.user_id = $1",
            &[&who.user.0],
        )
        .await?
        .iter()
        .flat_map(|r| {
            let lineage: Uuid = r.get(0);
            let counter = r
                .get::<_, Option<serde_json::Value>>(1)
                .and_then(|d| serde_json::from_value::<RuleDef>(d).ok())
                .map(|d| d.spec.counter(LineageId(lineage)).0);
            [Some(lineage), counter]
        })
        .flatten()
        .collect();
    if dev {
        for w in resets
            .iter()
            .filter(|w| w.sound() && known.contains(&w.lineage))
        {
            reset(db, now, who, *w).await?;
        }
    }
    let sent: Vec<&SentUsage> = sent
        .iter()
        .filter(|e| known.contains(&e.window.lineage))
        .collect();
    let lineages: Vec<Uuid> = sent.iter().map(|e| e.window.lineage).collect();
    let days: Vec<i32> = sent.iter().map(|e| e.window.window_day).collect();
    let hours: Vec<i16> = sent.iter().map(|e| e.window.sql_hour()).collect();
    let key = |r: &tokio_postgres::Row| WindowKey {
        lineage: r.get(0),
        window_day: r.get(1),
        window_hour: u8::try_from(r.get::<_, i16>(2)).ok(),
    };
    let generations: HashMap<WindowKey, i64> = db
        .query(
            "SELECT lineage, window_day, window_hour, generation FROM usage_resets \
             WHERE user_id = $1 AND (lineage, window_day, window_hour) IN \
             (SELECT * FROM unnest($2::uuid[], $3::integer[], $4::smallint[]))",
            &[&who.user.0, &lineages, &days, &hours],
        )
        .await?
        .iter()
        .map(|r| (key(r), r.get(3)))
        .collect();
    let mut held: HashMap<WindowKey, BTreeMap<Uuid, Counter>> = HashMap::new();
    for r in db
        .query(
            "SELECT lineage, window_day, window_hour, device_id, used_ms, spans \
             FROM usage_counters \
             WHERE user_id = $1 AND (lineage, window_day, window_hour) IN \
             (SELECT * FROM unnest($2::uuid[], $3::integer[], $4::smallint[]))",
            &[&who.user.0, &lineages, &days, &hours],
        )
        .await?
    {
        let counter = Counter {
            used: Duration::from_millis(r.get::<_, i64>(4).max(0) as u64),
            spans: unflat(&r.get::<_, Vec<i64>>(5)),
        };
        held.entry(key(&r)).or_default().insert(r.get(3), counter);
    }

    let mut totals = Vec::with_capacity(sent.len());
    let mut wrote = false;
    for e in sent {
        let Some(counter) = plausible(e, now) else {
            tracing::warn!(device = %who.device.0, window_day = e.window.window_day,
                window_hour = e.window.window_hour, used_ms = e.used_ms, "a device's counter can't be true: left out");
            continue;
        };
        let generation = generations.get(&e.window).copied().unwrap_or(0);
        let devices = held.entry(e.window).or_default();
        // Counted before a reset this device had not heard of: dropped.
        if e.generation >= generation {
            let own = devices.entry(who.device.0).or_default();
            let before = own.clone();
            own.merge(&counter);
            own.spans.shrink(MAX_SPANS);
            if *own != before {
                store(db, now, who, e.window, own).await?;
                wrote = true;
            }
        }
        totals.push(UsageTotal {
            window: e.window,
            generation,
            used_ms: devices.get(&who.device.0).map_or(0, |c| ms(c.used)),
            combined_ms: ms(combined(devices.values())),
        });
    }
    if wrote {
        prune(db, now, who).await?;
    }
    Ok(totals)
}

async fn store(
    db: &impl GenericClient,
    now: UnixMillis,
    who: DeviceAuth,
    w: WindowKey,
    c: &Counter,
) -> Result<(), DbError> {
    db.execute(
        "INSERT INTO usage_counters (user_id, lineage, window_day, window_hour, device_id, \
         used_ms, spans, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
         ON CONFLICT (user_id, lineage, window_day, window_hour, device_id) DO UPDATE \
         SET used_ms = EXCLUDED.used_ms, spans = EXCLUDED.spans, updated_at = EXCLUDED.updated_at",
        &[
            &who.user.0,
            &w.lineage,
            &w.window_day,
            &w.sql_hour(),
            &who.device.0,
            &(ms(c.used) as i64),
            &flat(&c.spans),
            &sql_time(now),
        ],
    )
    .await?;
    Ok(())
}

/// Drops what every device counted, and starts a new generation.
async fn reset(
    db: &impl GenericClient,
    now: UnixMillis,
    who: DeviceAuth,
    w: WindowKey,
) -> Result<(), DbError> {
    db.execute(
        "DELETE FROM usage_counters WHERE user_id = $1 AND lineage = $2 AND window_day = $3 \
         AND window_hour = $4",
        &[&who.user.0, &w.lineage, &w.window_day, &w.sql_hour()],
    )
    .await?;
    db.execute(
        "INSERT INTO usage_resets (user_id, lineage, window_day, window_hour, generation, \
         reset_at) VALUES ($1, $2, $3, $4, 1, $5) \
         ON CONFLICT (user_id, lineage, window_day, window_hour) DO UPDATE \
         SET generation = usage_resets.generation + 1, reset_at = EXCLUDED.reset_at",
        &[
            &who.user.0,
            &w.lineage,
            &w.window_day,
            &w.sql_hour(),
            &sql_time(now),
        ],
    )
    .await?;
    audit::record(
        db,
        now,
        Actor::Device {
            user: who.user,
            device: who.device,
        },
        "usage.reset",
        ("rule_lineage", Some(w.lineage)),
        json!({ "window_day": w.window_day, "window_hour": w.window_hour, "dev_mode": true }),
    )
    .await
}

async fn prune(db: &impl GenericClient, now: UnixMillis, who: DeviceAuth) -> Result<(), DbError> {
    let before = now.0.div_euclid(DAY_MS) as i32 - KEEP_DAYS;
    for table in ["usage_counters", "usage_resets"] {
        db.execute(
            &format!("DELETE FROM {table} WHERE user_id = $1 AND window_day < $2"),
            &[&who.user.0, &before],
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
