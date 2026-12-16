//! Operations: liveness, readiness and the instance's identity
//! ([server.md §6](../../docs/server.md#6-operations)). Metrics and
//! retention jobs come later.

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio_postgres::Client;
use uuid::Uuid;

use crate::AppState;
use crate::db::{DbError, migrate};

/// How long `/readyz` waits for the database.
const READY_TIMEOUT: Duration = Duration::from_secs(2);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
}

/// The process is up. Never touches the database, so a database outage
/// doesn't get the server restarted.
async fn healthz() -> &'static str {
    "ok"
}

/// Ready for traffic: the database answers and has this server's schema.
/// The reason is kept generic; details go to the log.
async fn readyz(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    match tokio::time::timeout(READY_TIMEOUT, ready(&state)).await {
        Ok(Ok(())) => (StatusCode::OK, Json(json!({ "status": "ready" }))),
        Ok(Err(reason)) => not_ready(reason),
        Err(_) => {
            tracing::warn!("readiness: the database did not answer in time");
            not_ready("database unreachable")
        }
    }
}

fn not_ready(reason: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "status": "not_ready", "reason": reason })),
    )
}

async fn ready(state: &AppState) -> Result<(), &'static str> {
    let client = state.pool.get().await.map_err(|e| {
        tracing::warn!("readiness: {e}");
        "database unreachable"
    })?;
    let status = migrate::status(&client).await.map_err(|e| {
        tracing::warn!("readiness: {e}");
        "database unreachable"
    })?;
    if status.is_current() {
        Ok(())
    } else {
        tracing::warn!(?status, "readiness: schema not current");
        Err("database schema not current")
    }
}

/// This server's id, created by the first migration.
pub async fn instance_id(client: &Client) -> Result<Uuid, DbError> {
    Ok(client
        .query_one("SELECT id FROM instance", &[])
        .await?
        .get(0))
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt;

    use super::*;
    use crate::testing;

    async fn get_path(state: AppState, path: &str) -> (StatusCode, String) {
        let res = crate::router(state)
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let body = to_bytes(res.into_body(), 64 * 1024).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn healthy_and_ready_on_a_current_schema() {
        let (state, _clock) = testing::state().await;
        assert_eq!(
            get_path(state.clone(), "/healthz").await,
            (StatusCode::OK, "ok".to_owned())
        );
        let (status, body) = get_path(state, "/readyz").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, r#"{"status":"ready"}"#);
    }

    #[tokio::test]
    async fn not_ready_until_migrated() {
        let state = AppState {
            pool: testing::empty_database().await,
            clock: testing::clock(),
            public_url: None,
            dev_mode: false,
        };
        let (status, body) = get_path(state.clone(), "/readyz").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("schema not current"), "{body}");
        // Liveness doesn't depend on the database.
        assert_eq!(get_path(state, "/healthz").await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn the_instance_keeps_its_id() {
        let pool = testing::database().await;
        let client = pool.get().await.unwrap();
        let id = instance_id(&client).await.unwrap();
        assert_eq!(instance_id(&client).await.unwrap(), id);
        // A second row would be a second identity: the schema forbids it.
        assert!(
            client
                .execute("INSERT INTO instance DEFAULT VALUES", &[])
                .await
                .is_err()
        );
    }
}
