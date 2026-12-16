//! clockblock sync server.
//!
//! One binary, modules that each own their tables
//! ([ADR 0003](../../docs/adr/0003-modular-monolith.md)), PostgreSQL only
//! ([ADR 0004](../../docs/adr/0004-storage.md)), stack in
//! [ADR 0037](../../docs/adr/0037-server-stack.md). The server is
//! authoritative for rules and aggregates, never a per-check oracle: clients
//! keep enforcing without it. See `docs/server.md`.

pub mod api;
pub mod audit;
pub mod auth;
pub mod config;
pub mod db;
pub mod directory;
pub mod ops;
pub mod scope;
#[cfg(test)]
mod testing;

use std::sync::Arc;

use axum::Router;
use clockblock_model::time::Clock;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;

/// What request handlers share.
#[derive(Clone)]
pub struct AppState {
    pub pool: db::Pool,
    /// Every time the server writes or compares comes from here.
    pub clock: Arc<dyn Clock>,
    /// `public_url` from the configuration, without a trailing slash.
    pub public_url: Option<String>,
    /// `dev_mode` from the configuration.
    pub dev_mode: bool,
}

impl AppState {
    /// Where devices open `/sync/v1`, if the public URL is known.
    pub fn sync_url(&self) -> Option<String> {
        let base = self.public_url.as_deref()?;
        let ws = match base.strip_prefix("https://") {
            Some(rest) => format!("wss://{rest}"),
            None => format!("ws://{}", base.strip_prefix("http://")?),
        };
        Some(format!("{ws}/sync/v1"))
    }
}

/// Every HTTP route. Paths and answers follow `proto/openapi.yaml`.
pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(ops::router())
        .merge(api::router())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Serves until `shutdown` completes, then lets open requests finish.
pub async fn serve(
    listener: TcpListener,
    state: AppState,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown)
        .await
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{Method, Request, StatusCode};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tower::ServiceExt;

    use super::*;

    /// Every path and method in the OpenAPI spec answers with one of the
    /// statuses the spec lists for it.
    #[tokio::test]
    async fn the_spec_and_the_routes_agree() {
        let spec: serde_yaml_ng::Value = serde_yaml_ng::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../proto/openapi.yaml"
        )))
        .unwrap();
        let (state, _clock) = testing::state().await;
        let paths = spec["paths"].as_mapping().unwrap();
        assert!(!paths.is_empty());
        for (path, ops) in paths {
            let path = path.as_str().unwrap();
            for (method, op) in ops.as_mapping().unwrap() {
                let method: Method = method.as_str().unwrap().to_uppercase().parse().unwrap();
                let res = router(state.clone())
                    .oneshot(
                        Request::builder()
                            .method(method.clone())
                            .uri(path)
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                let code = res.status().as_u16().to_string();
                assert!(
                    op["responses"].get(code.as_str()).is_some(),
                    "{method} {path} answered {code}, not in the spec"
                );
                let _ = to_bytes(res.into_body(), 1 << 20).await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn serves_over_tcp_and_stops() {
        let (state, _clock) = testing::state().await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(serve(listener, state, async {
            let _ = stopped.await;
        }));

        let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
        conn.write_all(b"GET /healthz HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut answer = String::new();
        conn.read_to_string(&mut answer).await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(answer.ends_with("ok"), "{answer}");

        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn unknown_paths_are_not_found() {
        let (state, _clock) = testing::state().await;
        let res = router(state)
            .oneshot(Request::get("/nowhere").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }
}
