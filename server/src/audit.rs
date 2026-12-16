//! Append-only audit log ([security-privacy.md](../../docs/security-privacy.md)).
//!
//! Every change goes in the same transaction as its entry: no change without
//! a trace, no trace of a change that was rolled back. Secrets (codes,
//! tokens) never go in `details`.

use clockblock_model::ids::{DeviceId, UserId};
use clockblock_model::time::UnixMillis;
use serde_json::Value;
use tokio_postgres::GenericClient;
use uuid::Uuid;

use crate::db::{DbError, from_sql_time, sql_time};

/// Who did it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// Someone running `clockblock-server` commands on the host: they can
    /// reach the database, so they can do anything anyway.
    Operator,
    User(UserId),
    /// A device, on behalf of its user.
    Device {
        user: UserId,
        device: DeviceId,
    },
    /// The server itself (scheduled changes, retention).
    System,
}

impl Actor {
    fn kind(self) -> &'static str {
        match self {
            Actor::Operator => "operator",
            Actor::User(_) => "user",
            Actor::Device { .. } => "device",
            Actor::System => "system",
        }
    }

    fn user(self) -> Option<Uuid> {
        match self {
            Actor::User(u) | Actor::Device { user: u, .. } => Some(u.0),
            Actor::Operator | Actor::System => None,
        }
    }

    fn device(self) -> Option<Uuid> {
        match self {
            Actor::Device { device, .. } => Some(device.0),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub at: UnixMillis,
    pub actor: Actor,
    pub action: String,
    pub object_kind: String,
    pub object_id: Option<Uuid>,
    pub details: Value,
}

/// Records `action` on `(object_kind, object_id)`. Call it inside the
/// transaction that makes the change.
pub async fn record(
    db: &impl GenericClient,
    at: UnixMillis,
    actor: Actor,
    action: &str,
    object: (&str, Option<Uuid>),
    details: Value,
) -> Result<(), DbError> {
    db.execute(
        "INSERT INTO audit_log (at, actor_kind, actor_user_id, actor_device_id, \
         action, object_kind, object_id, details) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        &[
            &sql_time(at),
            &actor.kind(),
            &actor.user(),
            &actor.device(),
            &action,
            &object.0,
            &object.1,
            &details,
        ],
    )
    .await?;
    Ok(())
}

/// The latest `limit` entries, newest first.
pub async fn latest(db: &impl GenericClient, limit: i64) -> Result<Vec<Entry>, DbError> {
    let rows = db
        .query(
            "SELECT at, actor_kind, actor_user_id, actor_device_id, action, object_kind, \
             object_id, details FROM audit_log ORDER BY id DESC LIMIT $1",
            &[&limit],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let user: Option<Uuid> = r.get(2);
            let device: Option<Uuid> = r.get(3);
            let actor = match (r.get::<_, &str>(1), user, device) {
                ("user", Some(u), _) => Actor::User(UserId(u)),
                ("device", Some(u), Some(d)) => Actor::Device {
                    user: UserId(u),
                    device: DeviceId(d),
                },
                ("operator", _, _) => Actor::Operator,
                _ => Actor::System,
            };
            Entry {
                at: from_sql_time(r.get(0)),
                actor,
                action: r.get(4),
                object_kind: r.get(5),
                object_id: r.get(6),
                details: r.get(7),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing;

    #[tokio::test]
    async fn entries_come_back_newest_first() {
        let pool = testing::database().await;
        let db = pool.get().await.unwrap();
        let (user, device) = (UserId::random(), DeviceId::random());
        record(
            &**db,
            UnixMillis(1_000),
            Actor::Operator,
            "a",
            ("user", Some(user.0)),
            json!({}),
        )
        .await
        .unwrap();
        record(
            &**db,
            UnixMillis(2_000),
            Actor::Device { user, device },
            "b",
            ("device", Some(device.0)),
            json!({ "name": "mac" }),
        )
        .await
        .unwrap();
        let entries = latest(&**db, 10).await.unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].action, "b");
        assert_eq!(entries[0].at, UnixMillis(2_000));
        assert_eq!(entries[0].actor, Actor::Device { user, device });
        assert_eq!(entries[0].details, json!({ "name": "mac" }));
        assert_eq!(entries[1].actor, Actor::Operator);
    }
}
