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
pub mod budgets;
pub mod check;
pub mod config;
pub mod db;
pub mod directory;
pub mod history;
pub mod net;
pub mod ops;
pub mod scope;
#[cfg(test)]
mod testing;
pub mod web;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Request};
use axum::http::StatusCode;
use axum::{Router, middleware};
use clockblock_model::time::Clock;
use ipnet::IpNet;
use tokio::net::TcpListener;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use auth::oidc::{OidcError, Provider};
use config::Config;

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
    /// `history` from the configuration.
    pub history: config::History,
    /// `trusted_proxies` from the configuration.
    pub trusted_proxies: Arc<[IpNet]>,
    /// Where people sign in, if anywhere.
    pub oidc: Option<Arc<Provider>>,
    pub limits: Arc<net::Limits>,
}

impl AppState {
    pub fn new(pool: db::Pool, clock: Arc<dyn Clock>, config: &Config) -> Result<Self, OidcError> {
        let oidc = match (&config.oidc, &config.public_url) {
            (Some(oidc), Some(url)) => Some(Arc::new(Provider::new(oidc, url)?)),
            _ => None,
        };
        Ok(Self {
            pool,
            clock,
            public_url: config.public_url.clone(),
            dev_mode: config.dev_mode,
            history: config.history,
            trusted_proxies: config.trusted_proxies.clone().into(),
            oidc,
            limits: Arc::default(),
        })
    }

    /// Whether browsers reach the server over HTTPS.
    pub fn is_https(&self) -> bool {
        self.public_url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://"))
    }

    /// `path` as browsers must ask for it: below `public_url`'s own path.
    pub fn link(&self, path: &str) -> String {
        let base = self
            .public_url
            .as_deref()
            .and_then(|u| u.split_once("://"))
            .and_then(|(_, rest)| rest.find('/').map(|i| &rest[i..]))
            .unwrap_or("");
        format!("{base}{path}")
    }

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
    let trace = TraceLayer::new_for_http().make_span_with(|req: &Request| {
        // Never the query: it can hold a sign-in code.
        tracing::debug_span!("request", method = %req.method(), path = req.uri().path())
    });
    let pages = web::router().layer(middleware::from_fn_with_state(
        state.clone(),
        web::draw_problems,
    ));
    Router::new()
        .merge(ops::router())
        .merge(api::router())
        .merge(pages)
        .layer(DefaultBodyLimit::max(net::BODY_LIMIT))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            net::REQUEST_TIMEOUT,
        ))
        .layer(middleware::from_fn(net::secure_headers))
        .layer(trace)
        .with_state(state)
}

/// Deletes history over its limit, for as long as the server runs.
pub async fn keep_house(state: AppState) {
    let mut every = tokio::time::interval(history::PRUNE_EVERY);
    loop {
        every.tick().await;
        let now = state.clock.now().wall;
        let done = match state.pool.get().await {
            Ok(mut db) => history::prune(&mut db, now, &state.history).await,
            Err(e) => Err(e.into()),
        };
        match done {
            Ok(0) => {}
            Ok(n) => tracing::info!("history: {n} stretches over the limit deleted"),
            Err(e) => tracing::error!("history: {}", db::whole(&e)),
        }
    }
}

/// Serves until `shutdown` completes, then lets open requests finish.
pub async fn serve(
    listener: TcpListener,
    state: AppState,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    // With each connection's address, for the limits per client.
    let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service)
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
