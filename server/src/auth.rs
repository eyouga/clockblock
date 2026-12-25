//! Who is calling. Devices show a token ([auth.md §3](../../docs/auth.md#3-devices),
//! [ADR 0007](../../docs/adr/0007-device-tokens-and-deprovisioning.md),
//! [ADR 0038](../../docs/adr/0038-operator-bootstrap-and-token-hashing.md));
//! people sign in with an identity provider ([`oidc`]) and get a
//! [`session`]. Token rotation comes later.
//!
//! A token is 256 random bits; the server keeps only its SHA-256. With that
//! much entropy a leaked hash can't be turned back into a token, so a slow
//! hash or a pepper would add nothing.

pub mod oidc;
pub mod session;

use clockblock_model::ids::{DeviceId, UserId};
use clockblock_model::time::UnixMillis;
use sha2::{Digest, Sha256};
use tokio_postgres::GenericClient;
use uuid::Uuid;

use crate::db::{DbError, sql_time};

/// Marks clockblock device tokens, for people and secret scanners.
pub const TOKEN_PREFIX: &str = "cbd_";

/// How often the last use of a token is written down, at most.
const LAST_USED_STEP_SECS: f64 = 60.0;

pub fn hash_secret(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

/// `N` bytes from the operating system's random generator.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the operating system's random generator");
    bytes
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 256 random bits.
pub fn random_hex() -> String {
    hex(&random_bytes::<32>())
}

/// A value that only the holder of `secret` can produce, and that does not
/// give `secret` away. Each `purpose` gets its own.
pub fn derive_secret(purpose: &str, secret: &str) -> String {
    hex(&hash_secret(&format!("{purpose}:{secret}")))
}

/// Equal? In a time that says nothing about where they differ.
pub fn same_secret(a: &str, b: &str) -> bool {
    hash_secret(a) == hash_secret(b)
}

fn new_token() -> String {
    format!("{TOKEN_PREFIX}{}", random_hex())
}

/// Gives `device` a new token and returns it. The only time it is seen.
pub async fn issue_device_token(
    db: &impl GenericClient,
    now: UnixMillis,
    device: DeviceId,
) -> Result<String, DbError> {
    let token = new_token();
    db.execute(
        "INSERT INTO device_tokens (id, device_id, token_hash, created_at) VALUES ($1, $2, $3, $4)",
        &[
            &Uuid::new_v4(),
            &device.0,
            &hash_secret(&token),
            &sql_time(now),
        ],
    )
    .await?;
    Ok(token)
}

/// Revokes every live token of `device`; returns how many.
pub async fn revoke_device_tokens(
    db: &impl GenericClient,
    now: UnixMillis,
    device: DeviceId,
) -> Result<u64, DbError> {
    Ok(db
        .execute(
            "UPDATE device_tokens SET revoked_at = $2 WHERE device_id = $1 AND revoked_at IS NULL",
            &[&device.0, &sql_time(now)],
        )
        .await?)
}

/// A device that proved itself with its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceAuth {
    pub device: DeviceId,
    pub user: UserId,
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("unknown token")]
    Unknown,
    /// The device was unenrolled: it should say so and follow its
    /// `devices.on_revoke` policy (auth.md §3).
    #[error("this device was revoked")]
    Revoked,
    /// The account is suspended or disabled; the device is not revoked.
    #[error("this account is not active")]
    UserInactive,
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<tokio_postgres::Error> for AuthError {
    fn from(e: tokio_postgres::Error) -> Self {
        AuthError::Db(e.into())
    }
}

/// Whose `token` this is. Notes the use, at most once a minute.
pub async fn authenticate_device(
    db: &impl GenericClient,
    now: UnixMillis,
    token: &str,
) -> Result<DeviceAuth, AuthError> {
    if !token.starts_with(TOKEN_PREFIX) {
        return Err(AuthError::Unknown);
    }
    let row = db
        .query_opt(
            "SELECT t.id, t.revoked_at IS NOT NULL, d.id, d.user_id, d.status, u.status \
             FROM device_tokens t JOIN devices d ON d.id = t.device_id \
             JOIN users u ON u.id = d.user_id WHERE t.token_hash = $1",
            &[&hash_secret(token)],
        )
        .await?
        .ok_or(AuthError::Unknown)?;
    let token_id: Uuid = row.get(0);
    if row.get::<_, bool>(1) || row.get::<_, &str>(4) != "active" {
        return Err(AuthError::Revoked);
    }
    if row.get::<_, &str>(5) != "active" {
        return Err(AuthError::UserInactive);
    }
    let auth = DeviceAuth {
        device: DeviceId(row.get(2)),
        user: UserId(row.get(3)),
    };
    let at = sql_time(now);
    db.execute(
        "UPDATE device_tokens SET last_used_at = $2 WHERE id = $1 AND (last_used_at IS NULL \
         OR last_used_at < $2::timestamptz - make_interval(secs => $3))",
        &[&token_id, &at, &LAST_USED_STEP_SECS],
    )
    .await?;
    db.execute(
        "UPDATE devices SET last_seen_at = $2 WHERE id = $1 AND (last_seen_at IS NULL \
         OR last_seen_at < $2::timestamptz - make_interval(secs => $3))",
        &[&auth.device.0, &at, &LAST_USED_STEP_SECS],
    )
    .await?;
    Ok(auth)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_random_and_marked() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert!(a.starts_with(TOKEN_PREFIX));
        assert_eq!(a.len(), TOKEN_PREFIX.len() + 64);
        assert!(
            a[TOKEN_PREFIX.len()..]
                .bytes()
                .all(|c| c.is_ascii_hexdigit())
        );
        assert_eq!(hash_secret(&a).len(), 32);
    }
}
