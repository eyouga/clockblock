//! People signed in on the web ([auth.md §5](../../../docs/auth.md#5-sessions),
//! [ADR 0041](../../../docs/adr/0041-web-sign-in-and-hardening.md)).
//!
//! The browser holds 256 random bits; the server keeps their SHA-256, so a
//! session can be ended here at any moment.

use std::time::Duration;

use clockblock_model::ids::UserId;
use clockblock_model::time::UnixMillis;
use serde_json::json;
use tokio_postgres::{Client, GenericClient};
use uuid::Uuid;

use super::oidc::Identity;
use super::{derive_secret, hash_secret, random_hex};
use crate::audit::{self, Actor};
use crate::db::{DbError, sql_time};
use crate::directory::{self, DirectoryError, User};

/// A session nobody uses ends after this long.
pub const IDLE: Duration = Duration::from_secs(30 * 60);
/// However much it is used, it ends after this long.
pub const MAX_AGE: Duration = Duration::from_secs(12 * 3600);

/// How often the last use of a session is written down, at most.
const SEEN_STEP: Duration = Duration::from_secs(60);

fn after(t: UnixMillis, d: Duration) -> UnixMillis {
    UnixMillis(t.0 + d.as_millis() as i64)
}

fn before(t: UnixMillis, d: Duration) -> UnixMillis {
    UnixMillis(t.0 - d.as_millis() as i64)
}

/// A person whose browser holds a live session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSession {
    pub id: Uuid,
    pub user: UserId,
    /// Goes in every form: another site can make a browser send the cookie,
    /// but can't read or guess this.
    pub form_token: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SignInError {
    #[error("this account is not active")]
    UserInactive,
    #[error(transparent)]
    Directory(#[from] DirectoryError),
}

impl From<DbError> for SignInError {
    fn from(e: DbError) -> Self {
        SignInError::Directory(e.into())
    }
}

impl From<tokio_postgres::Error> for SignInError {
    fn from(e: tokio_postgres::Error) -> Self {
        DbError::from(e).into()
    }
}

/// Signs `identity` in: its account (made now if it is new) and a session.
/// Returns the cookie's value, the only time it is seen.
pub async fn sign_in(
    db: &mut Client,
    now: UnixMillis,
    identity: &Identity,
) -> Result<(String, User), SignInError> {
    let tx = db.transaction().await?;
    let user = directory::user_signing_in(&tx, now, identity).await?;
    if user.status != "active" {
        return Err(SignInError::UserInactive);
    }
    tx.execute(
        "DELETE FROM web_sessions WHERE expires_at <= $1 OR last_seen_at <= $2",
        &[&sql_time(now), &sql_time(before(now, IDLE))],
    )
    .await?;
    let token = random_hex();
    let id = Uuid::new_v4();
    tx.execute(
        "INSERT INTO web_sessions (id, user_id, token_hash, created_at, last_seen_at, \
         expires_at) VALUES ($1, $2, $3, $4, $4, $5)",
        &[
            &id,
            &user.id.0,
            &hash_secret(&token),
            &sql_time(now),
            &sql_time(after(now, MAX_AGE)),
        ],
    )
    .await?;
    audit::record(
        &tx,
        now,
        Actor::User(user.id),
        "session.start",
        ("session", Some(id)),
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok((token, user))
}

/// Whose session `token` is, while it lasts and the account is active.
/// Notes the use, at most once a minute.
pub async fn authenticate(
    db: &impl GenericClient,
    now: UnixMillis,
    token: &str,
) -> Result<Option<WebSession>, DbError> {
    let Some(row) = db
        .query_opt(
            "SELECT s.id, s.user_id FROM web_sessions s JOIN users u ON u.id = s.user_id \
             WHERE s.token_hash = $1 AND s.expires_at > $2 AND s.last_seen_at > $3 \
             AND u.status = 'active'",
            &[
                &hash_secret(token),
                &sql_time(now),
                &sql_time(before(now, IDLE)),
            ],
        )
        .await?
    else {
        return Ok(None);
    };
    let session = WebSession {
        id: row.get(0),
        user: UserId(row.get(1)),
        form_token: derive_secret("form", token),
    };
    db.execute(
        "UPDATE web_sessions SET last_seen_at = $2 WHERE id = $1 AND last_seen_at < $3",
        &[
            &session.id,
            &sql_time(now),
            &sql_time(before(now, SEEN_STEP)),
        ],
    )
    .await?;
    Ok(Some(session))
}

/// Signs this browser out.
pub async fn end(db: &mut Client, now: UnixMillis, session: &WebSession) -> Result<(), DbError> {
    let tx = db.transaction().await?;
    let ended = tx
        .execute("DELETE FROM web_sessions WHERE id = $1", &[&session.id])
        .await?;
    if ended > 0 {
        audit::record(
            &tx,
            now,
            Actor::User(session.user),
            "session.end",
            ("session", Some(session.id)),
            json!({}),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Signs `user` out everywhere; returns from how many browsers.
pub async fn end_all(db: &impl GenericClient, user: UserId) -> Result<u64, DbError> {
    Ok(db
        .execute("DELETE FROM web_sessions WHERE user_id = $1", &[&user.0])
        .await?)
}

#[cfg(test)]
mod tests {
    use clockblock_model::time::Clock;

    use super::*;
    use crate::testing;

    fn ana(admin: bool) -> Identity {
        Identity {
            issuer: "https://auth.example.org".into(),
            subject: "ana-1".into(),
            name: Some("Ana".into()),
            admin,
        }
    }

    #[tokio::test]
    async fn sessions_end_when_unused_or_old() {
        let (pool, clock) = (testing::database().await, testing::clock());
        let db: &mut Client = &mut pool.get().await.unwrap();
        let minutes = |m: u64| Duration::from_secs(m * 60);

        let (token, user) = sign_in(db, clock.now().wall, &ana(false)).await.unwrap();
        let session = authenticate(db, clock.now().wall, &token).await.unwrap();
        assert_eq!(session.unwrap().user, user.id);
        assert_eq!(
            authenticate(db, clock.now().wall, "nonsense")
                .await
                .unwrap(),
            None
        );

        // Used every 29 minutes it lives, but only for twelve hours.
        let mut lived = Duration::ZERO;
        loop {
            clock.advance(minutes(29));
            lived += minutes(29);
            if authenticate(db, clock.now().wall, &token)
                .await
                .unwrap()
                .is_none()
            {
                break;
            }
        }
        assert!(lived >= MAX_AGE && lived < MAX_AGE + minutes(29));

        // Left alone, half an hour.
        let (token, _) = sign_in(db, clock.now().wall, &ana(false)).await.unwrap();
        clock.advance(minutes(30));
        assert_eq!(
            authenticate(db, clock.now().wall, &token).await.unwrap(),
            None
        );
        // Dead sessions are cleared when somebody signs in.
        sign_in(db, clock.now().wall, &ana(false)).await.unwrap();
        let left: i64 = db
            .query_one("SELECT count(*) FROM web_sessions", &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(left, 1);
    }

    #[tokio::test]
    async fn one_identity_is_one_account() {
        let (pool, clock) = (testing::database().await, testing::clock());
        let db: &mut Client = &mut pool.get().await.unwrap();
        let now = clock.now().wall;
        let (_, first) = sign_in(db, now, &ana(false)).await.unwrap();
        assert!(first.has_login && !first.is_admin);
        // The provider changed its mind about the admin claim.
        let (_, again) = sign_in(db, now, &ana(true)).await.unwrap();
        assert_eq!(again.id, first.id);
        assert!(again.is_admin);
        // The same subject at another provider is somebody else.
        let elsewhere = Identity {
            issuer: "https://other.example.org".into(),
            ..ana(false)
        };
        let (_, other) = sign_in(db, now, &elsewhere).await.unwrap();
        assert_ne!(other.id, first.id);

        let actions: Vec<String> = audit::latest(db, 20)
            .await
            .unwrap()
            .into_iter()
            .rev()
            .map(|e| e.action)
            .collect();
        assert_eq!(
            actions,
            [
                "user.create",
                "session.start",
                "user.admin",
                "session.start",
                "user.create",
                "session.start"
            ]
        );
    }

    #[tokio::test]
    async fn names_from_a_provider_are_made_to_fit() {
        let (pool, clock) = (testing::database().await, testing::clock());
        let db: &mut Client = &mut pool.get().await.unwrap();
        for (i, (given, kept)) in [
            (Some("  Ana\u{0} \n"), "Ana".to_owned()),
            (Some("é".repeat(300).as_str()), "é".repeat(100)),
            (Some("\t"), "Someone".to_owned()),
            (None, "Someone".to_owned()),
        ]
        .into_iter()
        .enumerate()
        {
            let identity = Identity {
                subject: format!("s{i}"),
                name: given.map(str::to_owned),
                ..ana(false)
            };
            let (_, user) = sign_in(db, clock.now().wall, &identity).await.unwrap();
            assert_eq!(user.display_name, kept);
        }
    }

    #[tokio::test]
    async fn a_disabled_account_is_out_at_once() {
        let (pool, clock) = (testing::database().await, testing::clock());
        let db: &mut Client = &mut pool.get().await.unwrap();
        let now = clock.now().wall;
        let (token, user) = sign_in(db, now, &ana(false)).await.unwrap();
        assert!(
            directory::set_user_enabled(db, now, Actor::Operator, user.id, false)
                .await
                .unwrap()
        );
        assert_eq!(authenticate(db, now, &token).await.unwrap(), None);
        assert!(matches!(
            sign_in(db, now, &ana(false)).await,
            Err(SignInError::UserInactive)
        ));
        // Enabled again: the old session does not come back.
        directory::set_user_enabled(db, now, Actor::Operator, user.id, true)
            .await
            .unwrap();
        assert_eq!(authenticate(db, now, &token).await.unwrap(), None);
        assert!(sign_in(db, now, &ana(false)).await.is_ok());
    }
}
