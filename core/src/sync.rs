//! Enrollment and sync over HTTP ([ADR 0039](../../docs/adr/0039-personal-sync.md)):
//! the I/O around the engine's sans-IO sync, shared by the daemon and the
//! mobile app. Blocking: run it off any UI or enforcement thread. The
//! engine's lock is held to build a request and to take its answer, never
//! during the network call.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use clockblock_model::history::Configure;
use clockblock_model::time::UnixMillis;
use serde_json::{Value, json};
use ureq::tls::{TlsConfig, TlsProvider};

use crate::api::{ApiError, Event, Reply, codes};
use crate::engine::{
    DEV_MODE_AVAILABLE, Engine, Enrollment, HistoryReport, Notice, SyncOutcome, SyncReport,
    clean_server_url,
};

/// How long one request may take, connecting included.
const TIMEOUT: Duration = Duration::from_secs(15);
/// How long the connection is kept for the next sync: longer than the time
/// between two, shorter than servers and proxies commonly keep it (75 s).
const KEEP: Duration = Duration::from_secs(60);
/// Rounds one sync may take: joining, then sending what was edited meanwhile.
const MAX_ROUNDS: usize = 3;
/// How long one exchange of history may take: up to a megabyte each way,
/// also on a slow phone network.
const HISTORY_TIMEOUT: Duration = Duration::from_secs(60);
/// Exchanges in a row before the rules have their turn again. The first
/// time there can be hundreds.
const HISTORY_ROUNDS: usize = 10;

fn lock(m: &Mutex<Engine>) -> MutexGuard<'_, Engine> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn agent() -> ureq::Agent {
    // ring, not aws-lc-rs: it cross-compiles to Android with the NDK alone.
    // rustls deprecates it for lacking post-quantum key exchange; classical
    // TLS 1.3 (X25519) is what most servers offer anyway. Revisit when the
    // Android build can take aws-lc.
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    ureq::Agent::config_builder()
        .max_idle_age(KEEP)
        .http_status_as_error(false)
        .user_agent(concat!("clockblock/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::Rustls)
                .unversioned_rustls_crypto_provider(crypto)
                .build(),
        )
        .build()
        .new_agent()
}

fn describe(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "the server did not answer in time".into(),
        ureq::Error::HostNotFound => "the server's name is unknown".into(),
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            format!("cannot reach the server ({e})")
        }
        other => other.to_string(),
    }
}

/// The connection of the last sync. Measured on a phone: about 7 KB for a
/// sync on a new one (mostly the server's certificates), 1.7 KB on this one.
#[derive(Default)]
struct Kept(Option<(ureq::Agent, UnixMillis)>);

/// Taken while a sync runs, so none waits for another.
static KEPT: Mutex<Kept> = Mutex::new(Kept(None));

impl Kept {
    /// Posts over the kept connection, or a new one. Only for requests that
    /// may arrive twice: the kept one can be dead without this device
    /// knowing (another network, a proxy that forgot it), and then the
    /// request is sent again.
    fn post(
        &mut self,
        now: UnixMillis,
        url: &str,
        token: &str,
        body: &Value,
        timeout: Duration,
    ) -> Result<(u16, String), String> {
        // By the wall clock: monotonic time stops while a device sleeps.
        let fresh = |at: &UnixMillis| (0..KEEP.as_millis() as i64).contains(&(now.0 - at.0));
        if let Some((agent, _)) = self.0.take().filter(|(_, at)| fresh(at)) {
            if let Ok(answer) = request(&agent, url, Some(token), Some(body), timeout) {
                self.0 = Some((agent, now));
                return Ok(answer);
            }
        }
        let agent = agent();
        let answer = request(&agent, url, Some(token), Some(body), timeout)?;
        self.0 = Some((agent, now));
        Ok(answer)
    }
}

/// [`Kept::post`] over this process's connection.
fn post(
    now: UnixMillis,
    url: &str,
    token: &str,
    body: &Value,
    timeout: Duration,
) -> Result<(u16, String), String> {
    let kept = || KEPT.lock().unwrap_or_else(|p| p.into_inner());
    let mut mine = std::mem::take(&mut *kept());
    let answer = mine.post(now, url, token, body, timeout);
    *kept() = mine;
    answer
}

/// `POST url` with a JSON body, or `GET` without one: status and body.
fn request(
    agent: &ureq::Agent,
    url: &str,
    token: Option<&str>,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<(u16, String), String> {
    let auth = token.map(|t| format!("Bearer {t}"));
    let res = match body {
        Some(b) => {
            let mut r = agent
                .post(url)
                .config()
                .timeout_global(Some(timeout))
                .build();
            if let Some(a) = &auth {
                r = r.header("Authorization", a);
            }
            r.send_json(b)
        }
        None => {
            let mut r = agent
                .get(url)
                .config()
                .timeout_global(Some(timeout))
                .build();
            if let Some(a) = &auth {
                r = r.header("Authorization", a);
            }
            r.call()
        }
    };
    let mut res = res.map_err(describe)?;
    let status = res.status().as_u16();
    let text = res.body_mut().read_to_string().map_err(describe)?;
    Ok((status, text))
}

fn refused(m: impl Into<String>) -> ApiError {
    ApiError::new(codes::REFUSED, m)
}

/// The `message` of a server error, or a fallback.
fn server_message(status: u16, body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("the server answered {status}"))
}

/// Enrolls this device with a code from the server's operator (or, later,
/// its web UI). The next sync sends this device's rules.
pub fn enroll(
    engine: &Mutex<Engine>,
    url: &str,
    code: &str,
    name: &str,
) -> Result<Value, ApiError> {
    if lock(engine).enrolled()? {
        return Err(refused("this device is already enrolled: leave first"));
    }
    let url = clean_server_url(url, DEV_MODE_AVAILABLE).map_err(refused)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(refused("give this device a name"));
    }
    let body = json!({
        "code": code,
        "name": name,
        "platform": std::env::consts::OS,
        "client_version": env!("CARGO_PKG_VERSION"),
    });
    // Name the address: a typo is the likeliest reason it fails.
    let agent = agent();
    let to = format!("{url}/api/v1/devices/enroll");
    let (status, text) = request(&agent, &to, None, Some(&body), TIMEOUT)
        .map_err(|e| refused(format!("{url}: {e}")))?;
    if status != 201 {
        return Err(refused(server_message(status, &text)));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| refused(e.to_string()))?;
    let field = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let token = field("token");
    if token.is_empty() {
        return Err(refused("the server sent no token"));
    }
    // The account's name, for people to check they used the right code.
    let user_name = request(
        &agent,
        &format!("{url}/api/v1/device"),
        Some(&token),
        None,
        TIMEOUT,
    )
    .ok()
    .and_then(|(_, t)| serde_json::from_str::<Value>(&t).ok())
    .and_then(|me| me["user_name"].as_str().map(str::to_owned))
    .unwrap_or_default();
    let e = Enrollment {
        url: url.clone(),
        token,
        device_id: field("device_id"),
        user_id: field("user_id"),
        user_name: user_name.clone(),
        device_name: name.to_owned(),
    };
    lock(engine).set_enrollment(&e)?;
    Ok(json!({ "server": url, "device_id": e.device_id, "user_name": user_name }))
}

/// Syncs now, if enrolled: `None` when not, or while another sync runs.
pub fn sync_once(engine: &Mutex<Engine>) -> Result<Option<(SyncReport, Vec<Event>)>, ApiError> {
    let mut last = None;
    let mut events = Vec::new();
    for _ in 0..MAX_ROUNDS {
        let (out, now) = {
            let mut e = lock(engine);
            (e.sync_request()?, e.now().wall)
        };
        let Some(out) = out else {
            break;
        };
        let answer = post(now, &out.url, &out.token, &out.body, TIMEOUT);
        let mut e = lock(engine);
        let before = e.desired_state().version;
        let report = e.sync_answer(&out, answer)?;
        if !report.changed.is_empty() || report.outcome == SyncOutcome::Refused {
            events.push(Event::rules_changed());
        }
        if e.desired_state().version != before {
            events.push(Event::state(&e));
        }
        if let (SyncOutcome::Refused, Some(m)) = (&report.outcome, &report.message) {
            events.push(Event::notice(&Notice::SyncRefused { message: m.clone() }));
        }
        let again = report.again;
        last = Some(report);
        if !again {
            break;
        }
    }
    Ok(last.map(|r| (r, events)))
}

/// Sends the user's choice, if there is one, and exchanges history until
/// both sides have it, or for `rounds`. `None` when not enrolled, or while
/// another exchange runs.
fn exchange(
    engine: &Mutex<Engine>,
    mut choice: Option<Configure>,
    rounds: usize,
) -> Result<Option<HistoryReport>, ApiError> {
    let mut last = None;
    for _ in 0..rounds {
        let (out, now) = {
            let mut e = lock(engine);
            (e.history_request(choice.take())?, e.now().wall)
        };
        let Some(out) = out else {
            break;
        };
        let answer = post(now, &out.url, &out.token, &out.body, HISTORY_TIMEOUT);
        let report = lock(engine).history_answer(&out, answer)?;
        let again = report.again;
        last = Some(report);
        if !again {
            break;
        }
    }
    Ok(last)
}

/// Exchanges history with the server if it is time to
/// ([ADR 0043](../../docs/adr/0043-history.md)); call every few seconds.
pub fn history_tick(engine: &Mutex<Engine>) -> Result<Option<HistoryReport>, ApiError> {
    // Its own statement: `exchange` locks again.
    let due = lock(engine).history_due()?;
    if due {
        exchange(engine, None, HISTORY_ROUNDS)
    } else {
        Ok(None)
    }
}

/// Tells the server what the user chose to share.
fn configure_history(engine: &Mutex<Engine>, choice: Configure) -> Result<Value, ApiError> {
    if !lock(engine).history_status()?.supported {
        return Err(refused(
            "this device is not enrolled, or its server is too old to share history",
        ));
    }
    // An exchange under way ends within its time limit.
    let mut report = exchange(engine, Some(choice), 1)?;
    for _ in 0..HISTORY_TIMEOUT.as_millis() / 100 {
        if report.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        report = exchange(engine, Some(choice), 1)?;
    }
    match report {
        Some(r) if r.outcome == SyncOutcome::Synced => {}
        Some(r) => return Err(refused(r.message.unwrap_or_default())),
        None => return Err(refused("another exchange is still under way: try again")),
    }
    Ok(json!(lock(engine).history_status()?))
}

/// The methods [`call`] handles: they block on the network.
pub const METHODS: &[&str] = &[
    "sync.enroll",
    "sync.now",
    "sync.tick",
    "history.configure",
    "history.sync",
];

/// The methods that reach the server; `None` for every other one, which
/// [`crate::api::call`] handles.
///
/// - `sync.enroll {url, code, name}` → `{server, device_id, user_name}`
/// - `sync.now` → the sync's report (`null` while another sync runs)
/// - `sync.tick`: syncs if due, and exchanges history if due (call every
///   few seconds) → the sync's report or `null`
/// - `history.configure {detail?, titles?}`: the user's choice, for the
///   account → `history.status`
/// - `history.sync`: exchanges history now → its report or `null`
pub fn call(
    engine: &Mutex<Engine>,
    method: &str,
    params: &Value,
) -> Option<Result<Reply, ApiError>> {
    let run = |due_only: bool| -> Result<Reply, ApiError> {
        if due_only && !lock(engine).sync_due()? {
            return Ok(Reply {
                result: Value::Null,
                events: Vec::new(),
            });
        }
        Ok(match sync_once(engine)? {
            Some((report, events)) => Reply {
                result: serde_json::to_value(&report).expect("reports serialize"),
                events,
            },
            None => Reply {
                result: Value::Null,
                events: Vec::new(),
            },
        })
    };
    Some(match method {
        "sync.enroll" => {
            let s = |k: &str| params[k].as_str().unwrap_or_default();
            enroll(engine, s("url"), s("code"), s("name")).map(|result| Reply {
                result,
                events: vec![Event::rules_changed()],
            })
        }
        "sync.now" => {
            // Its own statement: a guard in a `match` scrutinee would stay
            // locked through the arms, and `run` locks again.
            let enrolled = lock(engine).enrolled();
            match enrolled {
                Ok(true) => run(false),
                Ok(false) => Err(refused("this device is not enrolled")),
                Err(e) => Err(e.into()),
            }
        }
        "sync.tick" => run(true).inspect(|_| {
            // Not its caller's problem: `history.status` has the error.
            let _ = history_tick(engine);
        }),
        "history.configure" => serde_json::from_value(params.clone())
            .map_err(|e| ApiError::new(codes::INVALID_PARAMS, e.to_string()))
            .and_then(|choice| configure_history(engine, choice))
            .map(Reply::just),
        "history.sync" => exchange(engine, None, HISTORY_ROUNDS).map(|r| Reply::just(json!(r))),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use super::*;

    /// A server that answers `{}` at most `per_connection` times on each
    /// connection, then reads one more request and hangs up on it.
    struct Server {
        url: String,
        connections: Arc<AtomicUsize>,
        requests: Arc<AtomicUsize>,
    }

    fn server(per_connection: usize) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let s = Server {
            url: format!("http://{}/sync", listener.local_addr().unwrap()),
            connections: Arc::default(),
            requests: Arc::default(),
        };
        let (connections, requests) = (s.connections.clone(), s.requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                connections.fetch_add(1, SeqCst);
                let requests = requests.clone();
                std::thread::spawn(move || {
                    let mut stream = BufReader::new(stream.unwrap());
                    for n in 0.. {
                        let mut length = 0;
                        loop {
                            let mut line = String::new();
                            if stream.read_line(&mut line).unwrap_or(0) == 0 {
                                return;
                            }
                            let line = line.trim_end().to_ascii_lowercase();
                            if let Some(v) = line.strip_prefix("content-length:") {
                                length = v.trim().parse().unwrap();
                            }
                            if line.is_empty() {
                                break;
                            }
                        }
                        stream.read_exact(&mut vec![0; length]).unwrap();
                        requests.fetch_add(1, SeqCst);
                        if n == per_connection {
                            return;
                        }
                        stream
                            .get_mut()
                            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}")
                            .unwrap();
                    }
                });
            }
        });
        s
    }

    impl Server {
        fn sync(&self, kept: &mut Kept, at_secs: i64) -> Result<(u16, String), String> {
            // Without a length the body would be chunked: not read above.
            let now = UnixMillis(at_secs * 1000);
            kept.post(now, &self.url, "token", &json!({}), TIMEOUT)
        }

        /// `(connections, requests)` so far.
        fn seen(&self) -> (usize, usize) {
            (self.connections.load(SeqCst), self.requests.load(SeqCst))
        }
    }

    #[test]
    fn syncs_share_a_connection() {
        let s = server(usize::MAX);
        let mut kept = Kept::default();
        for n in 0..5 {
            assert_eq!(s.sync(&mut kept, n * 30), Ok((200, "{}".into())));
        }
        assert_eq!(s.seen(), (1, 5));
        // Asleep for an hour, or the clock went back: not trusted.
        s.sync(&mut kept, 3600).unwrap();
        assert_eq!(s.seen(), (2, 6));
        s.sync(&mut kept, 3500).unwrap();
        assert_eq!(s.seen(), (3, 7));
    }

    #[test]
    fn a_dead_connection_is_replaced_at_once() {
        let s = server(1);
        let mut kept = Kept::default();
        s.sync(&mut kept, 0).unwrap();
        assert_eq!(s.sync(&mut kept, 30), Ok((200, "{}".into())));
        assert_eq!(s.seen(), (2, 3), "asked again on a new one");
    }

    #[test]
    fn a_new_connection_that_fails_is_not_tried_again() {
        let s = server(0);
        let mut kept = Kept::default();
        assert!(s.sync(&mut kept, 0).is_err());
        assert_eq!(s.seen(), (1, 1));
        assert!(kept.0.is_none());
    }
}
