//! REST endpoints under `/api/v1` ([proto/openapi.yaml](../../proto/openapi.yaml)).
//! Handlers parse, call a domain module and answer; they decide nothing.

use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clockblock_model::history as wire;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::AppState;
use crate::auth::{self, AuthError, DeviceAuth};
use crate::db::{self, DbError};
use crate::directory::{self, DirectoryError, EnrollError, EnrollRequest};
use crate::history::{self, HistoryError};
use crate::net::{self, TooMany};
use crate::scope::{self, SyncError, SyncRequest, SyncResponse};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/devices/enroll", post(enroll))
        .route("/api/v1/device", get(this_device))
        .route(
            "/api/v1/sync",
            post(sync).layer(DefaultBodyLimit::max(net::SYNC_BODY_LIMIT)),
        )
        .route(
            "/api/v1/history",
            post(exchange_history).layer(DefaultBodyLimit::max(net::SYNC_BODY_LIMIT)),
        )
}

/// An error answer: `{"error": <code for programs>, "message": <for people>}`.
#[derive(Debug, PartialEq, Eq)]
pub enum ApiError {
    BadRequest(String),
    InvalidCode,
    Unauthorized,
    Revoked,
    UserInactive,
    /// The device must join its account's rules first.
    JoinRequired,
    /// The changes would leave the rules invalid; nothing was kept.
    Refused(String),
    TooManyRequests(TooMany),
    /// Logged where it happened; the answer says nothing more.
    Internal,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut wait = None;
        let (status, code, message) = match self {
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, "bad_request", m),
            ApiError::InvalidCode => (
                StatusCode::FORBIDDEN,
                "invalid_code",
                EnrollError::InvalidCode.to_string(),
            ),
            ApiError::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "a valid device token is required".into(),
            ),
            ApiError::Revoked => (
                StatusCode::UNAUTHORIZED,
                "revoked",
                AuthError::Revoked.to_string(),
            ),
            ApiError::UserInactive => (
                StatusCode::FORBIDDEN,
                "user_inactive",
                AuthError::UserInactive.to_string(),
            ),
            ApiError::JoinRequired => (
                StatusCode::CONFLICT,
                "join_required",
                SyncError::JoinRequired.to_string(),
            ),
            ApiError::Refused(m) => (StatusCode::UNPROCESSABLE_ENTITY, "refused", m),
            ApiError::TooManyRequests(e) => {
                let secs = e.seconds();
                wait = Some(secs);
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    "too_many_requests",
                    format!("too many tries: wait {secs} seconds"),
                )
            }
            ApiError::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "something went wrong on the server".into(),
            ),
        };
        let mut res = (status, Json(json!({ "error": code, "message": message }))).into_response();
        if status == StatusCode::UNAUTHORIZED {
            res.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        if let Some(secs) = wait {
            res.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        res
    }
}

impl From<DbError> for ApiError {
    fn from(e: DbError) -> Self {
        tracing::error!("{}", db::whole(&e));
        ApiError::Internal
    }
}

impl From<deadpool_postgres::PoolError> for ApiError {
    fn from(e: deadpool_postgres::PoolError) -> Self {
        DbError::from(e).into()
    }
}

impl From<EnrollError> for ApiError {
    fn from(e: EnrollError) -> Self {
        match e {
            EnrollError::InvalidCode => ApiError::InvalidCode,
            EnrollError::Invalid(m) => ApiError::BadRequest(m),
            EnrollError::Db(e) => e.into(),
        }
    }
}

impl From<AuthError> for ApiError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::Unknown => ApiError::Unauthorized,
            AuthError::Revoked => ApiError::Revoked,
            AuthError::UserInactive => ApiError::UserInactive,
            AuthError::Db(e) => e.into(),
        }
    }
}

impl From<DirectoryError> for ApiError {
    fn from(e: DirectoryError) -> Self {
        match e {
            DirectoryError::Invalid(m) => ApiError::BadRequest(m),
            DirectoryError::Db(e) => e.into(),
            other => {
                tracing::error!("{}", db::whole(&other));
                ApiError::Internal
            }
        }
    }
}

impl From<SyncError> for ApiError {
    fn from(e: SyncError) -> Self {
        match e {
            SyncError::JoinRequired => ApiError::JoinRequired,
            SyncError::Invalid(m) => ApiError::BadRequest(m),
            SyncError::Refused(m) => ApiError::Refused(m),
            SyncError::Db(e) => e.into(),
        }
    }
}

impl From<HistoryError> for ApiError {
    fn from(e: HistoryError) -> Self {
        match e {
            HistoryError::Invalid(m) => ApiError::BadRequest(m),
            HistoryError::Db(e) => e.into(),
        }
    }
}

/// Counts an attempt to enroll, before its body is read.
struct EnrollAttempt;

impl FromRequestParts<AppState> for EnrollAttempt {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        net::check(state, parts, &state.limits.enroll).map_err(ApiError::TooManyRequests)?;
        Ok(EnrollAttempt)
    }
}

/// `Authorization: Bearer <device token>`.
impl FromRequestParts<AppState> for DeviceAuth {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| token.trim())
            .ok_or(ApiError::Unauthorized)?;
        let db = state.pool.get().await?;
        Ok(auth::authenticate_device(&**db, state.clock.now().wall, token).await?)
    }
}

#[derive(Debug, Deserialize)]
struct EnrollBody {
    code: String,
    name: String,
    platform: String,
    #[serde(default)]
    client_version: Option<String>,
    #[serde(default)]
    capabilities: Option<Value>,
}

#[derive(Debug, Serialize)]
struct EnrolledBody {
    device_id: Uuid,
    user_id: Uuid,
    token: String,
    /// `None` without `public_url`: the device then derives it from the
    /// address it enrolled with.
    sync_url: Option<String>,
}

async fn enroll(
    State(state): State<AppState>,
    _: EnrollAttempt,
    body: Result<Json<EnrollBody>, JsonRejection>,
) -> Result<(StatusCode, Json<EnrolledBody>), ApiError> {
    let Json(body) = body.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let req = EnrollRequest {
        code: body.code,
        name: body.name,
        platform: body.platform,
        client_version: body.client_version,
        capabilities: body.capabilities,
    };
    let mut db = state.pool.get().await?;
    let enrolled = directory::enroll(&mut db, state.clock.now().wall, &req).await?;
    tracing::info!(device = %enrolled.device.0, user = %enrolled.user.0, "device enrolled");
    Ok((
        StatusCode::CREATED,
        Json(EnrolledBody {
            device_id: enrolled.device.0,
            user_id: enrolled.user.0,
            token: enrolled.token,
            sync_url: state.sync_url(),
        }),
    ))
}

#[derive(Debug, Serialize)]
struct DeviceBody {
    device_id: Uuid,
    user_id: Uuid,
    user_name: String,
    name: String,
    platform: String,
}

/// The calling device, as the server knows it: lets a client check its
/// enrollment and token.
async fn this_device(
    State(state): State<AppState>,
    auth: DeviceAuth,
) -> Result<Json<DeviceBody>, ApiError> {
    let db = state.pool.get().await?;
    let d = directory::device(&**db, auth.device).await?;
    Ok(Json(DeviceBody {
        device_id: d.id.0,
        user_id: d.user.0,
        user_name: d.user_name,
        name: d.name,
        platform: d.platform,
    }))
}

#[derive(Debug, Serialize)]
struct SyncBody {
    #[serde(flatten)]
    sync: SyncResponse,
    /// Tells the device whether to call `/api/v1/history`.
    history: wire::Status,
}

/// A device's personal sync ([ADR 0039](../../docs/adr/0039-personal-sync.md)).
async fn sync(
    State(state): State<AppState>,
    auth: DeviceAuth,
    body: Result<Json<SyncRequest>, JsonRejection>,
) -> Result<Json<SyncBody>, ApiError> {
    let Json(req) = body.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let mut db = state.pool.get().await?;
    let DeviceAuth { device, user } = auth;
    let res = scope::sync(&mut db, state.clock.now().wall, auth, state.dev_mode, req).await?;
    if res.joined.is_some() || res.scope.is_some() {
        tracing::info!(device = %device.0, version = res.version, joined = ?res.joined, "synced");
    }
    let history = history::status(&**db, user, &state.history).await?;
    Ok(Json(SyncBody { sync: res, history }))
}

/// What the account's devices did ([ADR 0043](../../docs/adr/0043-history.md)).
async fn exchange_history(
    State(state): State<AppState>,
    auth: DeviceAuth,
    body: Result<Json<wire::Request>, JsonRejection>,
) -> Result<Json<wire::Answer>, ApiError> {
    let Json(req) = body.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let mut db = state.pool.get().await?;
    let now = state.clock.now().wall;
    let res = history::exchange(&mut db, now, auth, &state.history, req).await?;
    Ok(Json(res))
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt;

    use clockblock_model::ids::DeviceId;

    use super::*;
    use crate::audit::Actor;
    use crate::directory::{DEFAULT_CODE_TTL, create_user, issue_code};
    use crate::testing;

    async fn call(state: &AppState, req: Request<Body>) -> (StatusCode, Value) {
        let res = crate::router(state.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn post_json(path: &str, body: &str) -> Request<Body> {
        Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    fn get_with(token: Option<&str>) -> Request<Body> {
        let mut req = Request::get("/api/v1/device");
        if let Some(t) = token {
            req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        req.body(Body::empty()).unwrap()
    }

    async fn new_code(state: &AppState) -> String {
        let db = &mut state.pool.get().await.unwrap();
        let now = state.clock.now().wall;
        let user = create_user(db, now, Actor::Operator, "Lucien")
            .await
            .unwrap();
        issue_code(db, now, Actor::Operator, user.id, DEFAULT_CODE_TTL)
            .await
            .unwrap()
            .code
    }

    #[tokio::test]
    async fn a_device_enrolls_and_knows_itself() {
        let (mut state, _clock) = testing::state().await;
        state.public_url = Some("https://cb.example.org/clockblock".into());
        let code = new_code(&state).await;
        let body = json!({ "code": code, "name": "biggie", "platform": "macos",
                           "client_version": "0.0.1", "capabilities": {}, "later": true });
        let (status, enrolled) = call(
            &state,
            post_json("/api/v1/devices/enroll", &body.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{enrolled}");
        assert_eq!(
            enrolled["sync_url"],
            "wss://cb.example.org/clockblock/sync/v1"
        );
        let token = enrolled["token"].as_str().unwrap();

        let (status, me) = call(&state, get_with(Some(token))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(me["device_id"], enrolled["device_id"]);
        assert_eq!(me["user_id"], enrolled["user_id"]);
        assert_eq!(
            (me["user_name"].as_str(), me["name"].as_str()),
            (Some("Lucien"), Some("biggie"))
        );

        let (status, err) = call(
            &state,
            post_json("/api/v1/devices/enroll", &body.to_string()),
        )
        .await;
        assert_eq!(
            (status, &err["error"]),
            (StatusCode::FORBIDDEN, &json!("invalid_code"))
        );
    }

    #[tokio::test]
    async fn tokens_are_checked() {
        let (state, _clock) = testing::state().await;
        let res = crate::router(state.clone())
            .oneshot(get_with(None))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(res.headers()[header::WWW_AUTHENTICATE], "Bearer");
        let (status, err) = call(&state, get_with(Some("cbd_0000"))).await;
        assert_eq!(
            (status, &err["error"]),
            (StatusCode::UNAUTHORIZED, &json!("unauthorized"))
        );

        let code = new_code(&state).await;
        let body = json!({ "code": code, "name": "phone", "platform": "android" });
        let (_, enrolled) = call(
            &state,
            post_json("/api/v1/devices/enroll", &body.to_string()),
        )
        .await;
        let device = DeviceId(enrolled["device_id"].as_str().unwrap().parse().unwrap());
        let db = &mut state.pool.get().await.unwrap();
        directory::revoke_device(db, state.clock.now().wall, Actor::Operator, device)
            .await
            .unwrap();
        let (status, err) = call(&state, get_with(enrolled["token"].as_str())).await;
        assert_eq!(
            (status, &err["error"]),
            (StatusCode::UNAUTHORIZED, &json!("revoked"))
        );
    }

    #[tokio::test]
    async fn malformed_requests_get_json_errors() {
        let (state, _clock) = testing::state().await;
        for body in [
            "{",
            r#"{"code": "ABCD-EFGH"}"#,
            r#"{"code": 1, "name": "x", "platform": "macos"}"#,
        ] {
            let (status, err) = call(&state, post_json("/api/v1/devices/enroll", body)).await;
            assert_eq!(
                (status, &err["error"]),
                (StatusCode::BAD_REQUEST, &json!("bad_request")),
                "{body}"
            );
            assert!(err["message"].as_str().is_some_and(|m| !m.is_empty()));
        }
        let body = r#"{"code": "ABCD-EFGH", "name": "x", "platform": "amiga"}"#;
        let (status, err) = call(&state, post_json("/api/v1/devices/enroll", body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(err["message"].as_str().unwrap().contains("platform"));
    }

    #[tokio::test]
    async fn a_device_syncs_its_rules() {
        let (state, _clock) = testing::state().await;
        let code = new_code(&state).await;
        let body = json!({ "code": code, "name": "biggie", "platform": "macos" });
        let (_, enrolled) = call(
            &state,
            post_json("/api/v1/devices/enroll", &body.to_string()),
        )
        .await;
        let token = enrolled["token"].as_str().unwrap().to_owned();
        let sync = |body: Value| {
            Request::post("/api/v1/sync")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(body.to_string()))
                .unwrap()
        };

        let (status, err) = call(&state, sync(json!({}))).await;
        assert_eq!(
            (status, &err["error"]),
            (StatusCode::CONFLICT, &json!("join_required"))
        );
        let bundle = json!({ "format": "clockblock.bundle/v1",
            "categories": [ { "id": "social", "matchers": [ { "kind": "domain", "pattern": "bsky.app" } ] } ],
            "rules": [ { "id": "social-daily", "type": "budget",
                         "spec": { "targets": [ { "category": "social" } ], "limit": "1h" } } ] });
        let (status, r) = call(&state, sync(json!({ "join": { "bundle": bundle } }))).await;
        assert_eq!(status, StatusCode::OK, "{r}");
        assert_eq!((&r["joined"], &r["version"]), (&json!("import"), &json!(1)));
        assert_eq!(r["scope"]["bundle"]["rules"][0]["id"], "social-daily");
        assert_eq!(r["scope"]["pending"], json!([]));

        let (status, r) = call(&state, sync(json!({ "version": 1 }))).await;
        assert_eq!((status, &r["scope"]), (StatusCode::OK, &Value::Null));

        let remove = json!({ "changes": [ { "id": Uuid::new_v4(), "kind": "category",
                                            "item_id": "social", "remove": true } ] });
        let (status, err) = call(&state, sync(remove)).await;
        assert_eq!(
            (status, &err["error"]),
            (StatusCode::UNPROCESSABLE_ENTITY, &json!("refused"))
        );
        assert!(err["message"].as_str().unwrap().contains("social"));
    }

    #[tokio::test]
    async fn enrollment_attempts_are_limited() {
        let (state, clock) = testing::state().await;
        let body = r#"{"code": "ABCD-EFGH", "name": "x", "platform": "macos"}"#;
        for _ in 0..10 {
            let (status, _) = call(&state, post_json("/api/v1/devices/enroll", body)).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
        let res = crate::router(state.clone())
            .oneshot(post_json("/api/v1/devices/enroll", body))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers()[header::RETRY_AFTER], "6");
        // Requests with a token neither count nor are stopped.
        let (status, _) = call(&state, get_with(Some("cbd_0000"))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        clock.advance(std::time::Duration::from_secs(6));
        let (status, _) = call(&state, post_json("/api/v1/devices/enroll", body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn only_sync_takes_large_bodies() {
        let (state, _clock) = testing::state().await;
        let large = json!({ "name": "x".repeat(net::BODY_LIMIT) }).to_string();
        let (status, err) = call(&state, post_json("/api/v1/devices/enroll", &large)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(err["message"].as_str().unwrap().contains("limit"), "{err}");

        let code = new_code(&state).await;
        let body = json!({ "code": code, "name": "biggie", "platform": "macos" });
        let (_, enrolled) = call(
            &state,
            post_json("/api/v1/devices/enroll", &body.to_string()),
        )
        .await;
        let token = enrolled["token"].as_str().unwrap();
        let req = Request::post("/api/v1/sync")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(large))
            .unwrap();
        // Read whole; the device just hasn't joined yet.
        let (status, err) = call(&state, req).await;
        assert_eq!(status, StatusCode::CONFLICT, "{err}");
    }

    /// RUSTSEC-2026-0650: strings inside strings used to get past the JSON
    /// parser's depth limit and take the whole server down, with no code or
    /// token needed.
    #[tokio::test]
    async fn hostile_json_is_an_error_not_a_crash() {
        let (state, _clock) = testing::state().await;
        // As deep as fits in a request.
        let mut nested = "1".to_owned();
        loop {
            let text = format!("{}{nested}{}", "[".repeat(120), "]".repeat(120))
                .replace('\\', "\\u005c")
                .replace('"', "\\u0022");
            let deeper = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
            if deeper.len() > net::BODY_LIMIT - 100 {
                break;
            }
            nested = deeper;
        }
        let body = format!(
            r#"{{"code":"ABCD-EFGH","name":"x","platform":"macos","capabilities":{nested}}}"#
        );
        let (status, err) = call(&state, post_json("/api/v1/devices/enroll", &body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    }
}
