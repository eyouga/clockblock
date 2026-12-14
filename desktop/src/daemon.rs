//! `clockblockd`: owns the [`Engine`], ticks it every second and serves the
//! local IPC socket. Helpers and the browser host subscribe to the desired
//! state; the CLI sends one-off requests.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clockblock_core::engine::{ActivityReport, Engine, EngineError};
use clockblock_core::ports::Target;
use clockblock_core::presets;
use clockblock_core::store::ItemKind;
use clockblock_model::duration_text;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

use crate::ipc::{IPC_VERSION, Request, RpcError, codes, notification, response, version_ok};

/// macOS apps focus mode never blocks: what the OS needs to work and to
/// recover, and clockblock's own helper ([client.md §4](../../docs/client.md)).
pub const MACOS_ESSENTIALS: &[&str] = &[
    "org.clockblock.helper",
    "com.apple.finder",
    "com.apple.dock",
    "com.apple.loginwindow",
    "com.apple.systempreferences",
    "com.apple.SecurityAgent",
    "com.apple.controlcenter",
    "com.apple.notificationcenterui",
    "com.apple.Spotlight",
    "com.apple.UserNotificationCenter",
    "com.apple.coreservices.uiagent",
];

pub struct Shared {
    engine: Mutex<Engine>,
    events: broadcast::Sender<Value>,
}

fn log(msg: impl std::fmt::Display) {
    eprintln!(
        "{} clockblockd: {msg}",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
}

impl Shared {
    pub fn new(engine: Engine) -> Arc<Self> {
        let (events, _) = broadcast::channel(256);
        Arc::new(Shared {
            engine: Mutex::new(engine),
            events,
        })
    }

    fn engine(&self) -> std::sync::MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn publish_state(&self, engine: &Engine) {
        let _ = self.events.send(notification(
            "state.changed",
            serde_json::to_value(engine.desired_state()).expect("serializable"),
        ));
    }

    /// One engine tick; publishes state changes and notices.
    pub fn tick(&self) {
        let mut e = self.engine();
        match e.tick() {
            Ok(out) => {
                if out.state_changed {
                    self.publish_state(&e);
                }
                for n in out.notices {
                    let _ = self.events.send(notification(
                        "notice",
                        serde_json::to_value(n).expect("serializable"),
                    ));
                }
            }
            Err(err) => log(format_args!("tick failed: {err}")),
        }
    }

    pub fn flush(&self) {
        if let Err(err) = self.engine().flush() {
            log(format_args!("flush failed: {err}"));
        }
    }

    /// Handles one request. `subscribed` is the connection's flag.
    pub fn dispatch(
        &self,
        method: &str,
        params: Value,
        subscribed: &mut bool,
    ) -> Result<Value, RpcError> {
        let bad = |e: serde_json::Error| RpcError::new(codes::INVALID_PARAMS, e.to_string());
        let to_value = |v: &dyn erased::Ser| Ok(v.value());
        match method {
            "ipc.hello" => {
                let min = params["min"].as_str().unwrap_or(IPC_VERSION);
                let max = params["max"].as_str().unwrap_or(IPC_VERSION);
                if !version_ok(min, max) {
                    return Err(RpcError::new(
                        codes::VERSION,
                        format!("this daemon speaks ipc {IPC_VERSION}, client wants {min}..{max}"),
                    ));
                }
                Ok(json!({ "version": IPC_VERSION, "daemon": env!("CARGO_PKG_VERSION") }))
            }
            "activity.report" => {
                let r: ActivityReport = serde_json::from_value(params).map_err(bad)?;
                let mut e = self.engine();
                let changed = e.report_activity(r).map_err(engine_err)?;
                if changed {
                    self.publish_state(&e);
                }
                Ok(json!({ "state_changed": changed }))
            }
            "state.get" => to_value(self.engine().desired_state()),
            "state.subscribe" => {
                *subscribed = true;
                to_value(self.engine().desired_state())
            }
            "status" => to_value(&self.engine().status()),
            "explain" => {
                let t: Target = serde_json::from_value(params["target"].clone()).map_err(bad)?;
                to_value(&self.engine().explain(&t))
            }
            "bundle.apply" => {
                let text = bundle_text(&params)?;
                let mut e = self.engine();
                let before = e.desired_state().version;
                let report = e.apply_bundle(&text).map_err(engine_err)?;
                if e.desired_state().version != before {
                    self.publish_state(&e);
                }
                let _ = self.events.send(notification("rules.changed", json!({})));
                to_value(&report)
            }
            "bundle.preview" => {
                let text = bundle_text(&params)?;
                to_value(&self.engine().preview_bundle(&text).map_err(engine_err)?)
            }
            "bundle.export" => Ok(json!({ "text": self.engine().export_bundle() })),
            "bundle.get" => {
                let e = self.engine();
                let desired = e.desired_bundle_value().map_err(engine_err)?;
                Ok(json!({ "current": e.bundle_value(), "desired": desired }))
            }
            "presets.list" => Ok(Value::Array(
                presets::all()
                    .iter()
                    .map(|p| json!({ "preset": p.preset, "name": p.name, "matchers": p.matchers }))
                    .collect(),
            )),
            "history.list" => {
                let limit = params["limit"].as_u64().unwrap_or(100).min(1000) as u32;
                let item = match (params["kind"].as_str(), params["id"].as_str()) {
                    (Some(k), Some(id)) => Some((
                        serde_json::from_value::<ItemKind>(json!(k)).map_err(bad)?,
                        id.to_owned(),
                    )),
                    _ => None,
                };
                let e = self.engine();
                let rows = e
                    .history(item.as_ref().map(|(k, id)| (*k, id.as_str())), limit)
                    .map_err(engine_err)?;
                to_value(&rows)
            }
            "screentime.get" => {
                let mut e = self.engine();
                let today = e.today();
                let day = |k: &str, default: i32| params[k].as_i64().map_or(default, |d| d as i32);
                let to = day("to", today);
                let from = match params["days"].as_i64() {
                    Some(n) => to - (n.clamp(1, 367) as i32) + 1,
                    None => day("from", to),
                };
                let from = from.min(to).max(to - 366);
                to_value(&e.screen_time(from, to).map_err(engine_err)?)
            }
            "pending.list" => to_value(&self.engine().pending().map_err(engine_err)?),
            "pending.cancel" => {
                let id = params["id"]
                    .as_i64()
                    .ok_or_else(|| RpcError::new(codes::INVALID_PARAMS, "missing id"))?;
                self.engine().cancel_pending(id).map_err(engine_err)?;
                let _ = self.events.send(notification("rules.changed", json!({})));
                Ok(json!({ "cancelled": id }))
            }
            "bypass.start" => {
                let reason = params["reason"].as_str().unwrap_or("");
                let duration = match params["duration"].as_str() {
                    Some(d) => Some(
                        duration_text::parse(d)
                            .map_err(|e| RpcError::new(codes::INVALID_PARAMS, e))?,
                    ),
                    None => None,
                };
                let targets: Option<Vec<Target>> = match params.get("targets") {
                    Some(t) if !t.is_null() => {
                        Some(serde_json::from_value(t.clone()).map_err(bad)?)
                    }
                    _ => None,
                };
                let mut e = self.engine();
                let info = e
                    .start_bypass(reason, duration, targets)
                    .map_err(engine_err)?;
                self.publish_state(&e);
                let _ = self.events.send(notification(
                    "notice",
                    json!({ "kind": "bypass_started", "until_ms": info.until_ms }),
                ));
                to_value(&info)
            }
            "bypass.end" => {
                let mut e = self.engine();
                let ended = e.end_bypass().map_err(engine_err)?;
                if ended {
                    self.publish_state(&e);
                }
                Ok(json!({ "ended": ended }))
            }
            "audit.list" => {
                let limit = params["limit"].as_u64().unwrap_or(30).min(1000) as u32;
                let rows = self.engine().audit_log(limit).map_err(engine_err)?;
                Ok(Value::Array(
                    rows.into_iter()
                        .map(|(at, kind, detail)| {
                            json!({
                                "at_ms": at,
                                "kind": kind,
                                "detail": serde_json::from_str::<Value>(&detail).unwrap_or(Value::Null),
                            })
                        })
                        .collect(),
                ))
            }
            _ => Err(RpcError::new(
                codes::METHOD_NOT_FOUND,
                format!("unknown method {method}"),
            )),
        }
    }

    /// Parses and handles one line. `None` for notifications (no id).
    pub fn handle_line(&self, line: &str, subscribed: &mut bool) -> Option<Value> {
        let req: Request = match serde_json::from_str(line) {
            Ok(r) => r,
            Err(e) => {
                return Some(response(
                    Value::Null,
                    Err(RpcError::new(codes::PARSE_ERROR, e.to_string())),
                ));
            }
        };
        let result = self.dispatch(&req.method, req.params, subscribed);
        if let Err(e) = &result {
            if e.code != codes::REFUSED && e.code != codes::NOT_FOUND {
                log(format_args!("{}: {}", req.method, e.message));
            }
        }
        req.id.map(|id| response(id, result))
    }
}

mod erased {
    pub trait Ser {
        fn value(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Ser for T {
        fn value(&self) -> serde_json::Value {
            serde_json::to_value(self).expect("serializable")
        }
    }
}

/// A bundle given as `text` (YAML or JSON) or as a `bundle` object.
fn bundle_text(params: &Value) -> Result<String, RpcError> {
    if let Some(t) = params["text"].as_str() {
        return Ok(t.to_owned());
    }
    match &params["bundle"] {
        b @ Value::Object(_) => Ok(b.to_string()), // JSON is YAML
        _ => Err(RpcError::new(
            codes::INVALID_PARAMS,
            "missing text or bundle",
        )),
    }
}

fn engine_err(e: EngineError) -> RpcError {
    match e {
        EngineError::Bundle(m) | EngineError::Bypass(m) => RpcError::new(codes::REFUSED, m),
        EngineError::NotFound(m) => RpcError::new(codes::NOT_FOUND, m),
        EngineError::Store(e) => RpcError::new(codes::INTERNAL, e.to_string()),
    }
}

async fn serve(stream: UnixStream, shared: Arc<Shared>) {
    let (r, mut w) = stream.into_split();
    let mut lines = BufReader::new(r).lines();
    let mut events = shared.events.subscribe();
    let mut subscribed = false;
    loop {
        let out = tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(l)) if l.trim().is_empty() => continue,
                Ok(Some(l)) => shared.handle_line(&l, &mut subscribed),
                _ => break,
            },
            ev = events.recv(), if subscribed => match ev {
                Ok(v) => Some(v),
                Err(broadcast::error::RecvError::Lagged(_)) => Some(notification(
                    "state.changed",
                    serde_json::to_value(shared.engine().desired_state()).expect("serializable"),
                )),
                Err(broadcast::error::RecvError::Closed) => break,
            },
        };
        if let Some(v) = out {
            let mut buf = v.to_string();
            buf.push('\n');
            if w.write_all(buf.as_bytes()).await.is_err() {
                break;
            }
        }
    }
}

/// Binds the socket: refuses if another daemon answers, removes a stale file.
fn bind(path: &Path) -> std::io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    if path.exists() {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                format!("another clockblockd is running on {}", path.display()),
            ));
        }
        std::fs::remove_file(path)?;
    }
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

/// Runs until SIGINT/SIGTERM.
pub async fn run(socket: PathBuf, shared: Arc<Shared>) -> std::io::Result<()> {
    let listener = bind(&socket)?;
    log(format_args!("listening on {}", socket.display()));
    let ticker = {
        let shared = shared.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                every.tick().await;
                shared.tick();
            }
        })
    };
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    loop {
        tokio::select! {
            conn = listener.accept() => match conn {
                Ok((stream, _)) => { tokio::spawn(serve(stream, shared.clone())); }
                Err(e) => log(format_args!("accept failed: {e}")),
            },
            _ = tokio::signal::ctrl_c() => break,
            _ = term.recv() => break,
        }
    }
    ticker.abort();
    shared.flush();
    let _ = std::fs::remove_file(&socket);
    log("stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clockblock_core::engine::EngineConfig;
    use clockblock_core::store::Store;
    use clockblock_model::time::{Clock, FakeClock, UnixMillis};

    fn shared() -> (Arc<FakeClock>, Arc<Shared>) {
        let clock = Arc::new(FakeClock::new(UnixMillis(1_797_238_800_000)));
        let c: Arc<dyn Clock> = clock.clone();
        let e = Engine::open(
            Store::in_memory().unwrap(),
            c,
            Box::new(|_| 3600),
            EngineConfig::default(),
        )
        .unwrap();
        (clock, Shared::new(e))
    }

    fn call(s: &Shared, line: &str) -> Value {
        let mut sub = false;
        s.handle_line(line, &mut sub).expect("response")
    }

    #[test]
    fn requests_and_errors() {
        let (_, s) = shared();
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":1,"method":"ipc.hello","params":{"min":"1.0","max":"1.0"}}"#,
        );
        assert_eq!(r["result"]["version"], "1.0");
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":2,"method":"ipc.hello","params":{"min":"2.0","max":"3.0"}}"#,
        );
        assert_eq!(r["error"]["code"], codes::VERSION);
        let r = call(&s, r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#);
        assert_eq!(r["error"]["code"], codes::METHOD_NOT_FOUND);
        let r = call(&s, "not json");
        assert_eq!(r["error"]["code"], codes::PARSE_ERROR);
        let bundle = "format: clockblock.bundle/v1\nrules:\n  - id: yt\n    type: schedule\n    spec:\n      targets: [ { domain: youtube.com } ]\n      when: [ { start: \"00:00\", end: \"00:00\" } ]\n";
        let req = json!({"jsonrpc":"2.0","id":4,"method":"bundle.apply","params":{"text": bundle}});
        let r = call(&s, &req.to_string());
        assert_eq!(r["result"]["applied"].as_array().unwrap().len(), 1, "{r}");
        let req = json!({"jsonrpc":"2.0","id":5,"method":"explain","params":{"target":{"kind":"domain","host":"m.youtube.com"}}});
        let r = call(&s, &req.to_string());
        assert_eq!(r["result"]["level"], "block");
        let req =
            json!({"jsonrpc":"2.0","id":6,"method":"bypass.start","params":{"reason":"too short"}});
        assert_eq!(call(&s, &req.to_string())["error"]["code"], codes::REFUSED);
        // Notifications get no response.
        let mut sub = false;
        assert!(
            s.handle_line(r#"{"jsonrpc":"2.0","method":"status"}"#, &mut sub)
                .is_none()
        );
    }

    fn rpc(s: &Shared, method: &str, params: Value) -> Value {
        let req = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        let r = call(s, &req.to_string());
        assert!(r.get("error").is_none(), "{method}: {r}");
        r["result"].clone()
    }

    #[test]
    fn control_center_methods() {
        let (_, s) = shared();
        let bundle = json!({
            "format": "clockblock.bundle/v1",
            "categories": [{ "id": "video", "name": "Video", "preset": "clockblock/video@1" }],
            "rules": [{ "id": "v", "type": "budget",
                        "spec": { "targets": [{ "category": "video" }], "limit": "1h" } }]
        });
        let r = rpc(&s, "bundle.apply", json!({ "bundle": bundle }));
        assert_eq!(r["applied"].as_array().unwrap().len(), 2, "{r}");

        let mut current = rpc(&s, "bundle.get", json!({}))["desired"].clone();
        assert_eq!(current["rules"][0]["spec"]["limit"], "1h");
        current["rules"][0]["spec"]["limit"] = json!("2h");
        let preview = rpc(&s, "bundle.preview", json!({ "bundle": current }));
        assert_eq!(preview["pending"].as_array().unwrap().len(), 1);
        assert!(
            rpc(&s, "pending.list", json!({}))
                .as_array()
                .unwrap()
                .is_empty()
        );

        let history = rpc(&s, "history.list", json!({ "kind": "rule", "id": "v" }));
        assert_eq!(history.as_array().unwrap().len(), 1);
        assert_eq!(history[0]["old"], Value::Null);
        assert_eq!(history[0]["new"]["spec"]["limit"], "1h");

        let presets = rpc(&s, "presets.list", json!({}));
        assert!(
            presets
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["preset"] == "clockblock/video@1")
        );

        let st = rpc(&s, "screentime.get", json!({}));
        assert_eq!(st["days"].as_array().unwrap().len(), 1);
        let week = rpc(&s, "screentime.get", json!({ "days": 7 }));
        assert_eq!(week["days"].as_array().unwrap().len(), 7);
        assert_eq!(st["days"][0]["date"], "2026-12-14");
    }

    #[tokio::test]
    async fn subscribers_receive_state_changes() {
        let (_, s) = shared();
        let dir = std::env::temp_dir().join(format!("cbd-{}", std::process::id()));
        let path = dir.join("d.sock");
        let server = tokio::spawn(run(path.clone(), s.clone()));
        // Wait for the socket.
        for _ in 0..100 {
            if path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let stream = UnixStream::connect(&path).await.unwrap();
        let (r, mut w) = stream.into_split();
        let mut lines = BufReader::new(r).lines();
        w.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"state.subscribe\"}\n")
            .await
            .unwrap();
        let first: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        let v0 = first["result"]["version"].as_u64().unwrap();

        let bundle = "format: clockblock.bundle/v1\nrules:\n  - id: yt\n    type: schedule\n    spec:\n      targets: [ { domain: youtube.com } ]\n      when: [ { start: \"00:00\", end: \"00:00\" } ]\n";
        let req = json!({"jsonrpc":"2.0","id":2,"method":"bundle.apply","params":{"text": bundle}});
        w.write_all(format!("{req}\n").as_bytes()).await.unwrap();
        let mut got_state = false;
        let mut got_reply = false;
        while !(got_state && got_reply) {
            let v: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            if v["method"] == "state.changed" {
                assert!(v["params"]["version"].as_u64().unwrap() > v0);
                assert_eq!(v["params"]["entries"][0]["level"], "block");
                got_state = true;
            } else if v["id"] == 2 {
                got_reply = true;
            }
        }
        server.abort();
        let _ = std::fs::remove_dir_all(dir);
    }
}
