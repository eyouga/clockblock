//! `clockblockd`: owns the [`Engine`], ticks it every second and serves the
//! local IPC socket. Helpers and the browser host subscribe to the desired
//! state; the CLI sends one-off requests.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clockblock_core::api;
use clockblock_core::engine::{Engine, SyncOutcome};
use clockblock_core::sync;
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

    fn publish(&self, events: Vec<api::Event>) {
        for e in events {
            let _ = self.events.send(notification(e.method, e.params));
        }
    }

    /// One engine tick; publishes state changes and notices.
    pub fn tick(&self) {
        let result = api::tick(&mut self.engine());
        match result {
            Ok(events) => self.publish(events),
            Err(err) => log(format_args!("tick failed: {err}")),
        }
    }

    /// Syncs with the server if enrolled and due; logs what changed.
    /// Blocking: runs on its own thread. `last` is the last outcome logged.
    pub fn sync_tick(&self, last: &mut Option<String>) {
        // Unlocked again before syncing, which locks on its own.
        let due = self.engine().sync_due();
        match due {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => return log(format_args!("sync: {err}")),
        }
        let (report, events) = match sync::sync_once(&self.engine) {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(err) => return log(format_args!("sync failed: {}", err.message)),
        };
        self.publish(events);
        let line = match (&report.outcome, &report.message) {
            (SyncOutcome::Synced, _) => "synced".to_owned(),
            (o, Some(m)) => format!("{o:?}: {m}"),
            (o, None) => format!("{o:?}"),
        };
        if last.as_deref() != Some(line.as_str()) {
            log(format_args!("sync: {line}"));
            *last = Some(line);
        }
        if let Some(j) = &report.joined {
            log(format_args!("sync: joined the server ({j})"));
        }
        for c in &report.changed {
            log(format_args!("sync: {c}"));
        }
    }

    /// Exchanges history with the account's other devices, if due (ADR 0043).
    /// Blocking, as [`Shared::sync_tick`].
    pub fn history_tick(&self, last: &mut Option<String>) {
        let line = match sync::history_tick(&self.engine) {
            Ok(None) => return,
            Ok(Some(r)) => match r.message {
                None => "exchanged".to_owned(),
                Some(m) => format!("{:?}: {m}", r.outcome),
            },
            Err(err) => format!("failed: {}", err.message),
        };
        if last.as_deref() != Some(line.as_str()) {
            log(format_args!("history: {line}"));
            *last = Some(line);
        }
    }

    pub fn flush(&self) {
        if let Err(err) = self.engine().flush() {
            log(format_args!("flush failed: {err}"));
        }
    }

    /// Handles one request. `subscribed` is the connection's flag. Methods
    /// other than the handshake and subscriptions are the core's
    /// ([`api::call`]); the events they cause go to subscribers.
    pub fn dispatch(
        &self,
        method: &str,
        params: Value,
        subscribed: &mut bool,
    ) -> Result<Value, RpcError> {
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
            "state.subscribe" => {
                *subscribed = true;
                Ok(serde_json::to_value(self.engine().desired_state()).expect("serializable"))
            }
            _ => {
                let reply = match sync::call(&self.engine, method, &params) {
                    Some(r) => r?,
                    None => api::call(&mut self.engine(), method, &params)?,
                };
                self.publish(reply.events);
                Ok(reply.result)
            }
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

/// The request reaches the server ([`sync::METHODS`]): handle it off the
/// runtime's only thread, which keeps enforcing meanwhile.
fn reaches_server(line: &str) -> bool {
    serde_json::from_str::<Request>(line).is_ok_and(|r| sync::METHODS.contains(&r.method.as_str()))
}

async fn serve(stream: UnixStream, shared: Arc<Shared>) {
    let (r, mut w) = stream.into_split();
    let mut lines = BufReader::new(r).lines();
    let mut events = shared.events.subscribe();
    let mut subscribed = false;
    // Replies of what waits for the network, in the order they are ready:
    // the client goes on reporting activity over this connection meanwhile.
    let (reply, mut replies) = tokio::sync::mpsc::unbounded_channel();
    loop {
        let out = tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(l)) if l.trim().is_empty() => continue,
                Ok(Some(l)) if reaches_server(&l) => {
                    let (shared, reply) = (shared.clone(), reply.clone());
                    tokio::task::spawn_blocking(move || {
                        if let Some(v) = shared.handle_line(&l, &mut false) {
                            // The client may be gone by now.
                            let _ = reply.send(v);
                        }
                    });
                    continue;
                }
                Ok(Some(l)) => shared.handle_line(&l, &mut subscribed),
                _ => break,
            },
            Some(v) = replies.recv() => Some(v),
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
    // Syncing blocks on the network: a thread of its own (ADR 0039).
    {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("sync".into())
            .spawn(move || {
                let (mut last, mut last_history) = (None, None);
                loop {
                    shared.sync_tick(&mut last);
                    shared.history_tick(&mut last_history);
                    std::thread::sleep(Duration::from_secs(2));
                }
            })?;
    }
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

        // Older versions are listed, marked superseded.
        let presets = rpc(&s, "presets.list", json!({}));
        let find = |id: &str| {
            presets
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["preset"] == id)
                .cloned()
                .unwrap()
        };
        assert_eq!(find("clockblock/video@2")["group"], "Topics");
        assert!(find("clockblock/video@2").get("superseded").is_none());
        assert_eq!(find("clockblock/video@1")["superseded"], true);
        let suggested = rpc(
            &s,
            "presets.suggest",
            json!({ "targets": [{ "domain": "www.youtube.com/shorts/x" }, { "category": "video" }] }),
        );
        assert_eq!(suggested[0]["preset"], "clockblock/youtube@1");
        assert_eq!(suggested[1]["preset"], "clockblock/youtube-shorts@2");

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

    /// Activity has to be heard while an exchange with the server hangs.
    #[tokio::test]
    async fn a_slow_server_holds_up_nothing_else() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let (client, daemon) = UnixStream::pair().unwrap();
        tokio::spawn(serve(daemon, shared().1));
        let (r, mut w) = client.into_split();
        let mut replies = BufReader::new(r).lines();
        let code = json!({ "url": url, "code": "ABCD-EFGH-JKLM", "name": "mac" });
        for (id, method, params) in [(1, "sync.enroll", code), (2, "status", json!({}))] {
            let r = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            w.write_all(format!("{r}\n").as_bytes()).await.unwrap();
        }
        let first = replies.next_line().await.unwrap().unwrap();
        assert!(first.contains(r#""id":2"#), "{first}");
        // It hangs up without an answer.
        drop(server.accept().unwrap());
        drop(server);
        let second: Value =
            serde_json::from_str(&replies.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(second["id"], 1);
        assert!(second["error"]["message"].is_string(), "{second}");
    }
}
