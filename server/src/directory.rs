//! Directory: users, devices and enrollment codes
//! ([server.md §1](../../docs/server.md#1-modules),
//! [auth.md §3](../../docs/auth.md#3-devices),
//! [protocol.md §5](../../docs/protocol.md#5-rest-for-enrollment-and-sync)).
//! Circles, memberships and grants come with M4 slice 5; until then the
//! operator issues codes ([ADR 0038](../../docs/adr/0038-operator-bootstrap-and-token-hashing.md)).
//!
//! Public operations that write run their own transaction, with the audit
//! entry inside it.

use std::time::Duration;

use clockblock_model::ids::{DeviceId, UserId};
use clockblock_model::time::UnixMillis;
use serde_json::{Value, json};
use tokio_postgres::{Client, GenericClient, Row};
use uuid::Uuid;

use crate::audit::{self, Actor};
use crate::auth::oidc::Identity;
use crate::auth::{self, hash_secret, random_bytes, session};
use crate::db::{DbError, from_sql_time, sql_time};

pub const PLATFORMS: &[&str] = &["macos", "linux", "windows", "android", "ios"];
pub const DEFAULT_CODE_TTL: Duration = Duration::from_secs(15 * 60);
pub const MAX_CODE_TTL: Duration = Duration::from_secs(24 * 3600);
const MIN_CODE_TTL: Duration = Duration::from_secs(60);
const MAX_NAME_CHARS: usize = 100;

/// Crockford's base 32: no I, L, O or U to misread.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 8 characters, 40 bits: out of reach of guessing in a code's lifetime.
const CODE_LEN: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum DirectoryError {
    #[error("{0}")]
    Invalid(String),
    #[error("no {0}")]
    NotFound(String),
    #[error("{0}")]
    Ambiguous(String),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<tokio_postgres::Error> for DirectoryError {
    fn from(e: tokio_postgres::Error) -> Self {
        DirectoryError::Db(e.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub display_name: String,
    pub is_minor: bool,
    /// `active`, `suspended` or `disabled`.
    pub status: String,
    /// Has an identity-provider login.
    pub has_login: bool,
    /// An instance admin, as of the last sign-in.
    pub is_admin: bool,
    pub created_at: UnixMillis,
}

const USER_FIELDS: &str =
    "id, display_name, is_minor, status, oidc_sub IS NOT NULL, is_admin_cached, created_at";

fn user_from(r: &Row) -> User {
    User {
        id: UserId(r.get(0)),
        display_name: r.get(1),
        is_minor: r.get(2),
        status: r.get(3),
        has_login: r.get(4),
        is_admin: r.get(5),
        created_at: from_sql_time(r.get(6)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    pub user: UserId,
    pub user_name: String,
    pub name: String,
    pub platform: String,
    /// `active` or `revoked`.
    pub status: String,
    pub created_at: UnixMillis,
    pub last_seen_at: Option<UnixMillis>,
}

const DEVICE_SELECT: &str = "SELECT d.id, d.user_id, u.display_name, d.name, d.platform, \
     d.status, d.created_at, d.last_seen_at FROM devices d JOIN users u ON u.id = d.user_id";

fn device_from(r: &Row) -> Device {
    Device {
        id: DeviceId(r.get(0)),
        user: UserId(r.get(1)),
        user_name: r.get(2),
        name: r.get(3),
        platform: r.get(4),
        status: r.get(5),
        created_at: from_sql_time(r.get(6)),
        last_seen_at: r.get::<_, Option<_>>(7).map(from_sql_time),
    }
}

/// Trimmed, 1 to 100 characters, no control characters.
fn clean_name(what: &str, name: &str) -> Result<String, String> {
    let name = name.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_NAME_CHARS {
        return Err(format!("{what} must be 1 to {MAX_NAME_CHARS} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err(format!("{what} can't contain control characters"));
    }
    Ok(name.to_owned())
}

// ---- users -------------------------------------------------------------

/// A new adult account without an identity-provider login. An operator
/// creates one for themself while there is none; a link code adds the
/// login later.
pub async fn create_user(
    db: &mut Client,
    now: UnixMillis,
    actor: Actor,
    display_name: &str,
) -> Result<User, DirectoryError> {
    let name = clean_name("a name", display_name).map_err(DirectoryError::Invalid)?;
    let id = UserId::random();
    let created_by = match actor {
        Actor::User(u) => Some(u.0),
        _ => None,
    };
    let tx = db.transaction().await?;
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO users (id, display_name, created_by, created_at) \
                 VALUES ($1, $2, $3, $4) RETURNING {USER_FIELDS}"
            ),
            &[&id.0, &name, &created_by, &sql_time(now)],
        )
        .await?;
    audit::record(
        &tx,
        now,
        actor,
        "user.create",
        ("user", Some(id.0)),
        json!({ "display_name": name }),
    )
    .await?;
    tx.commit().await?;
    Ok(user_from(&row))
}

/// The account of someone the identity provider vouches for, made now if this
/// is their first time ([auth.md §1](../../docs/auth.md#1-oidc)). Whether they
/// are an admin is the provider's call, at every sign-in. Runs in the
/// caller's transaction. The account may not be active: that is for the
/// caller to check.
pub async fn user_signing_in(
    tx: &tokio_postgres::Transaction<'_>,
    now: UnixMillis,
    who: &Identity,
) -> Result<User, DirectoryError> {
    let name = provider_name(who.name.as_deref());
    // Two first sign-ins at once: one makes the account, both use it.
    let created = tx
        .query_opt(
            &format!(
                "INSERT INTO users (id, oidc_issuer, oidc_sub, display_name, is_admin_cached, \
                 created_at) VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT (oidc_issuer, oidc_sub) DO NOTHING RETURNING {USER_FIELDS}"
            ),
            &[
                &UserId::random().0,
                &who.issuer,
                &who.subject,
                &name,
                &who.admin,
                &sql_time(now),
            ],
        )
        .await?;
    if let Some(row) = created {
        let user = user_from(&row);
        audit::record(
            tx,
            now,
            Actor::User(user.id),
            "user.create",
            ("user", Some(user.id.0)),
            json!({ "display_name": name, "issuer": who.issuer, "admin": who.admin }),
        )
        .await?;
        return Ok(user);
    }
    let row = tx
        .query_one(
            &format!(
                "SELECT {USER_FIELDS} FROM users WHERE oidc_issuer = $1 AND oidc_sub = $2 \
                 FOR UPDATE"
            ),
            &[&who.issuer, &who.subject],
        )
        .await?;
    let mut user = user_from(&row);
    if user.is_admin != who.admin {
        user.is_admin = who.admin;
        tx.execute(
            "UPDATE users SET is_admin_cached = $2 WHERE id = $1",
            &[&user.id.0, &who.admin],
        )
        .await?;
        audit::record(
            tx,
            now,
            Actor::System,
            "user.admin",
            ("user", Some(user.id.0)),
            json!({ "admin": who.admin }),
        )
        .await?;
    }
    Ok(user)
}

/// A provider's name for someone, made to fit ours. Nobody is refused over
/// their name.
fn provider_name(given: Option<&str>) -> String {
    let name: String = given
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    match name.trim() {
        "" => "Someone".into(),
        name => name.to_owned(),
    }
}

/// Disables or enables an account. A disabled one is signed out at once and
/// can't sign in; its devices stay enrolled but are answered `user_inactive`.
/// `false` if it already was so.
pub async fn set_user_enabled(
    db: &mut Client,
    now: UnixMillis,
    actor: Actor,
    id: UserId,
    enabled: bool,
) -> Result<bool, DirectoryError> {
    let tx = db.transaction().await?;
    let user = find_user(&tx, &id.0.to_string()).await?;
    let status = if enabled { "active" } else { "disabled" };
    if user.status == status {
        return Ok(false);
    }
    tx.execute(
        "UPDATE users SET status = $2, disabled_at = $3 WHERE id = $1",
        &[&id.0, &status, &(!enabled).then(|| sql_time(now))],
    )
    .await?;
    if !enabled {
        session::end_all(&tx, id).await?;
    }
    audit::record(
        &tx,
        now,
        actor,
        if enabled {
            "user.enable"
        } else {
            "user.disable"
        },
        ("user", Some(id.0)),
        json!({}),
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn users(db: &impl GenericClient) -> Result<Vec<User>, DirectoryError> {
    let rows = db
        .query(
            &format!("SELECT {USER_FIELDS} FROM users ORDER BY created_at, id"),
            &[],
        )
        .await?;
    Ok(rows.iter().map(user_from).collect())
}

/// A user by id, or by name if only one has it (case ignored).
pub async fn find_user(db: &impl GenericClient, key: &str) -> Result<User, DirectoryError> {
    let rows = match Uuid::parse_str(key.trim()) {
        Ok(id) => {
            db.query(
                &format!("SELECT {USER_FIELDS} FROM users WHERE id = $1"),
                &[&id],
            )
            .await?
        }
        Err(_) => {
            db.query(
                &format!("SELECT {USER_FIELDS} FROM users WHERE lower(display_name) = lower($1)"),
                &[&key.trim()],
            )
            .await?
        }
    };
    match rows.as_slice() {
        [] => Err(DirectoryError::NotFound(format!("user {key:?}"))),
        [one] => Ok(user_from(one)),
        many => Err(DirectoryError::Ambiguous(format!(
            "{} users are named {key:?}: use the id",
            many.len()
        ))),
    }
}

// ---- devices -----------------------------------------------------------

/// Devices, of one user or of everyone, oldest first.
pub async fn devices(
    db: &impl GenericClient,
    user: Option<UserId>,
) -> Result<Vec<Device>, DirectoryError> {
    let rows = match user {
        Some(u) => {
            db.query(
                &format!("{DEVICE_SELECT} WHERE d.user_id = $1 ORDER BY d.created_at, d.id"),
                &[&u.0],
            )
            .await?
        }
        None => {
            db.query(&format!("{DEVICE_SELECT} ORDER BY d.created_at, d.id"), &[])
                .await?
        }
    };
    Ok(rows.iter().map(device_from).collect())
}

pub async fn device(db: &impl GenericClient, id: DeviceId) -> Result<Device, DirectoryError> {
    db.query_opt(&format!("{DEVICE_SELECT} WHERE d.id = $1"), &[&id.0])
        .await?
        .map(|r| device_from(&r))
        .ok_or_else(|| DirectoryError::NotFound(format!("device {}", id.0)))
}

/// A device by id, or by name if only one has it (case ignored).
pub async fn find_device(db: &impl GenericClient, key: &str) -> Result<Device, DirectoryError> {
    let rows = match Uuid::parse_str(key.trim()) {
        Ok(id) => {
            db.query(&format!("{DEVICE_SELECT} WHERE d.id = $1"), &[&id])
                .await?
        }
        Err(_) => {
            db.query(
                &format!("{DEVICE_SELECT} WHERE lower(d.name) = lower($1)"),
                &[&key.trim()],
            )
            .await?
        }
    };
    match rows.as_slice() {
        [] => Err(DirectoryError::NotFound(format!("device {key:?}"))),
        [one] => Ok(device_from(one)),
        many => Err(DirectoryError::Ambiguous(format!(
            "{} devices are named {key:?}: use the id",
            many.len()
        ))),
    }
}

/// Unenrolls `id` and revokes its tokens. `false` if it already was.
pub async fn revoke_device(
    db: &mut Client,
    now: UnixMillis,
    actor: Actor,
    id: DeviceId,
) -> Result<bool, DirectoryError> {
    let tx = db.transaction().await?;
    let changed = tx
        .execute(
            "UPDATE devices SET status = 'revoked', revoked_at = $2 \
             WHERE id = $1 AND status = 'active'",
            &[&id.0, &sql_time(now)],
        )
        .await?;
    if changed == 0 {
        // Unknown, or revoked before.
        device(&tx, id).await?;
        return Ok(false);
    }
    let tokens = auth::revoke_device_tokens(&tx, now, id).await?;
    audit::record(
        &tx,
        now,
        actor,
        "device.revoke",
        ("device", Some(id.0)),
        json!({ "tokens": tokens }),
    )
    .await?;
    tx.commit().await?;
    Ok(true)
}

// ---- enrollment codes --------------------------------------------------

fn new_code() -> String {
    let bits = random_bytes::<5>()
        .iter()
        .fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
    (0..CODE_LEN)
        .rev()
        .map(|i| char::from(CODE_ALPHABET[((bits >> (i * 5)) & 31) as usize]))
        .collect()
}

/// The canonical form of a typed code: separators and spaces dropped, upper
/// case, and O, I and L read as the digits people mistook them for. `None`
/// if it can't be a code.
pub fn normalize_code(typed: &str) -> Option<String> {
    let mut code = String::with_capacity(CODE_LEN);
    for c in typed.chars() {
        let c = match c.to_ascii_uppercase() {
            '-' | ' ' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !CODE_ALPHABET.contains(&(c as u8)) {
            return None;
        }
        code.push(c);
    }
    (code.len() == CODE_LEN).then_some(code)
}

/// `ABCD-EFGH`.
pub fn display_code(code: &str) -> String {
    format!("{}-{}", &code[..4], &code[4..])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedCode {
    /// As shown to people: `ABCD-EFGH`.
    pub code: String,
    pub expires_at: UnixMillis,
}

/// A single-use code that enrolls one device for `user`.
pub async fn issue_code(
    db: &mut Client,
    now: UnixMillis,
    actor: Actor,
    user: UserId,
    ttl: Duration,
) -> Result<IssuedCode, DirectoryError> {
    if !(MIN_CODE_TTL..=MAX_CODE_TTL).contains(&ttl) {
        return Err(DirectoryError::Invalid(
            "a code lasts from 1 minute to 24 hours".into(),
        ));
    }
    let tx = db.transaction().await?;
    let target = find_user(&tx, &user.0.to_string()).await?;
    if target.status != "active" {
        return Err(DirectoryError::Invalid(format!(
            "{} is {}",
            target.display_name, target.status
        )));
    }
    let code = new_code();
    let expires_at = UnixMillis(now.0 + i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX));
    let issued_by = match actor {
        Actor::User(u) => Some(u.0),
        _ => None,
    };
    let id = Uuid::new_v4();
    tx.execute(
        "INSERT INTO enrollment_codes (id, code_hash, for_user_id, issued_by, created_at, \
         expires_at) VALUES ($1, $2, $3, $4, $5, $6)",
        &[
            &id,
            &hash_secret(&code),
            &user.0,
            &issued_by,
            &sql_time(now),
            &sql_time(expires_at),
        ],
    )
    .await?;
    audit::record(
        &tx,
        now,
        actor,
        "enrollment_code.issue",
        ("user", Some(user.0)),
        json!({ "code_id": id, "expires_at_ms": expires_at.0 }),
    )
    .await?;
    tx.commit().await?;
    Ok(IssuedCode {
        code: display_code(&code),
        expires_at,
    })
}

/// What a device sends to enroll ([protocol.md §5](../../docs/protocol.md#5-rest-for-enrollment-and-sync)).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnrollRequest {
    pub code: String,
    pub name: String,
    pub platform: String,
    pub client_version: Option<String>,
    pub capabilities: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrolled {
    pub device: DeviceId,
    pub user: UserId,
    /// Shown once: the device keeps it, the server only its hash.
    pub token: String,
}

#[derive(Debug, thiserror::Error)]
pub enum EnrollError {
    /// Unknown, used, expired, or for an account that is not active: the
    /// answer doesn't say which.
    #[error("the code is unknown, used or expired")]
    InvalidCode,
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<tokio_postgres::Error> for EnrollError {
    fn from(e: tokio_postgres::Error) -> Self {
        EnrollError::Db(e.into())
    }
}

/// Uses a code: a new device for its user, and that device's token.
pub async fn enroll(
    db: &mut Client,
    now: UnixMillis,
    req: &EnrollRequest,
) -> Result<Enrolled, EnrollError> {
    let name = clean_name("the device name", &req.name).map_err(EnrollError::Invalid)?;
    if !PLATFORMS.contains(&req.platform.as_str()) {
        return Err(EnrollError::Invalid(format!(
            "unknown platform {:?}: one of {}",
            req.platform,
            PLATFORMS.join(", ")
        )));
    }
    if req.client_version.as_ref().is_some_and(|v| v.len() > 64) {
        return Err(EnrollError::Invalid("client_version is too long".into()));
    }
    let capabilities = match &req.capabilities {
        None => json!({}),
        Some(c @ Value::Object(_)) => c.clone(),
        Some(_) => {
            return Err(EnrollError::Invalid(
                "capabilities must be an object".into(),
            ));
        }
    };
    let code = normalize_code(&req.code).ok_or(EnrollError::InvalidCode)?;

    let tx = db.transaction().await?;
    // FOR UPDATE: two devices racing with one code, only one gets it.
    let row = tx
        .query_opt(
            "SELECT c.id, c.for_user_id, c.issued_by, c.device_id IS NOT NULL, u.status \
             FROM enrollment_codes c JOIN users u ON u.id = c.for_user_id \
             WHERE c.code_hash = $1 AND c.used_at IS NULL AND c.expires_at > $2 \
             FOR UPDATE OF c",
            &[&hash_secret(&code), &sql_time(now)],
        )
        .await?
        .ok_or(EnrollError::InvalidCode)?;
    let code_id: Uuid = row.get(0);
    let user = UserId(row.get(1));
    let issued_by: Option<Uuid> = row.get(2);
    if row.get::<_, &str>(4) != "active" {
        return Err(EnrollError::InvalidCode);
    }
    if row.get::<_, bool>(3) {
        return Err(EnrollError::Invalid(
            "re-enrolling a device is not supported yet".into(),
        ));
    }
    let device = DeviceId::random();
    tx.execute(
        "INSERT INTO devices (id, user_id, name, platform, client_version, capabilities, \
         enrolled_by, created_at, last_seen_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)",
        &[
            &device.0,
            &user.0,
            &name,
            &req.platform,
            &req.client_version,
            &capabilities,
            &issued_by,
            &sql_time(now),
        ],
    )
    .await?;
    tx.execute(
        "UPDATE enrollment_codes SET used_at = $2, used_by_device = $3 WHERE id = $1",
        &[&code_id, &sql_time(now), &device.0],
    )
    .await?;
    let token = auth::issue_device_token(&tx, now, device).await?;
    audit::record(
        &tx,
        now,
        Actor::Device { user, device },
        "device.enroll",
        ("device", Some(device.0)),
        json!({ "name": name, "platform": req.platform, "code_id": code_id }),
    )
    .await?;
    tx.commit().await?;
    Ok(Enrolled {
        device,
        user,
        token,
    })
}

#[cfg(test)]
mod tests;
