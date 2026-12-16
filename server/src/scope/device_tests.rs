//! End to end: the owner's Mac and phone, as real device cores, enroll and
//! sync over HTTP through this server. One fake clock for all three.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use clockblock_core::engine::{Engine, EngineConfig, SyncOutcome, SyncReport};
use clockblock_core::store::Store;
use clockblock_core::sync;
use clockblock_model::time::{Clock, FakeClock};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::audit::Actor;
use crate::directory::{DEFAULT_CODE_TTL, create_user, issue_code};
use crate::{AppState, testing};

type Core = Arc<Mutex<Engine>>;

const MAC: &str = r#"
format: clockblock.bundle/v1
categories:
  - id: social
    matchers: [ { kind: domain, pattern: bsky.app } ]
rules:
  - id: social-daily
    type: budget
    spec: { targets: [ { category: social } ], limit: 1h }
"#;

const PHONE: &str = r#"
format: clockblock.bundle/v1
categories:
  - id: social
    matchers:
      - { kind: domain, pattern: bsky.app }
      - { kind: app_id, pattern: com.instagram.android }
  - id: video
    matchers: [ { kind: app_id, pattern: com.google.android.youtube } ]
rules:
  - id: social-daily
    name: Social
    type: budget
    spec: { targets: [ { category: social } ], limit: 30m }
  - id: video-daily
    type: budget
    spec: { targets: [ { category: video } ], limit: 45m }
"#;

struct Server {
    url: String,
    state: AppState,
    clock: Arc<FakeClock>,
    stop: Option<oneshot::Sender<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

async fn server() -> Server {
    let (state, clock) = testing::state().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    tokio::spawn(crate::serve(listener, state.clone(), async {
        let _ = stopped.await;
    }));
    Server {
        url,
        state,
        clock,
        stop: Some(stop),
    }
}

impl Server {
    async fn code(&self, user: &str) -> String {
        let mut conn = self.state.pool.get().await.unwrap();
        let db: &mut tokio_postgres::Client = &mut conn;
        let now = self.clock.now().wall;
        let id = match crate::directory::find_user(&*db, user).await {
            Ok(u) => u.id,
            Err(_) => {
                create_user(db, now, Actor::Operator, user)
                    .await
                    .unwrap()
                    .id
            }
        };
        issue_code(db, now, Actor::Operator, id, DEFAULT_CODE_TTL)
            .await
            .unwrap()
            .code
    }

    fn core(&self, bundle: &str) -> Core {
        let clock: Arc<dyn Clock> = self.clock.clone();
        let mut e = Engine::open(
            Store::in_memory().unwrap(),
            clock,
            Box::new(|_| 0),
            EngineConfig::default(),
        )
        .unwrap();
        e.apply_bundle(bundle).unwrap();
        Arc::new(Mutex::new(e))
    }

    async fn enroll(&self, core: &Core, name: &str) {
        let (core, url, code, name) = (
            core.clone(),
            self.url.clone(),
            self.code("Lucien").await,
            name.to_owned(),
        );
        let r = tokio::task::spawn_blocking(move || sync::enroll(&core, &url, &code, &name))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(r["user_name"], "Lucien");
    }
}

/// Through `sync::call`, as the daemon and the app do.
async fn sync_now(core: &Core) -> SyncReport {
    let core = core.clone();
    let reply = tokio::task::spawn_blocking(move || {
        sync::call(&core, "sync.now", &Value::Null).expect("a sync method")
    });
    let reply = tokio::time::timeout(Duration::from_secs(20), reply)
        .await
        .expect("no deadlock")
        .unwrap()
        .unwrap();
    let r = &reply.result;
    assert_eq!(r["outcome"], "synced", "{r}");
    let changed = r["changed"].as_array().unwrap().iter();
    SyncReport {
        outcome: SyncOutcome::Synced,
        message: None,
        joined: r["joined"].as_str().map(str::to_owned),
        changed: changed.map(|c| c.as_str().unwrap().to_owned()).collect(),
        again: false,
    }
}

fn bundle(core: &Core) -> Value {
    core.lock().unwrap().bundle_value()
}

fn rule_of(core: &Core, rule: &str) -> Value {
    let b = bundle(core);
    let r = b["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == rule);
    r.cloned().unwrap_or(Value::Null)
}

fn limit(core: &Core, rule: &str) -> Value {
    rule_of(core, rule)["spec"]["limit"].clone()
}

fn apply(core: &Core, bundle: &str) {
    core.lock().unwrap().apply_bundle(bundle).unwrap();
}

fn waiting(core: &Core) -> Vec<String> {
    let e = core.lock().unwrap();
    e.pending()
        .unwrap()
        .into_iter()
        .map(|p| p.summary)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mac_and_the_phone_share_their_rules() {
    let s = server().await;
    let (mac, phone) = (s.core(MAC), s.core(PHONE));

    s.enroll(&mac, "biggie").await;
    assert_eq!(sync_now(&mac).await.joined.as_deref(), Some("import"));

    s.enroll(&phone, "pixel").await;
    let r = sync_now(&phone).await;
    assert_eq!(r.joined.as_deref(), Some("merge"));
    // Both made a `social-daily`: two rules, neither replaces the other.
    // The phone's moves to a free id, named after the phone.
    assert_eq!(limit(&phone, "social-daily"), "1h");
    assert_eq!(limit(&phone, "social-daily-2"), "30m");
    assert_eq!(limit(&phone, "video-daily"), "45m");
    assert_eq!(rule_of(&phone, "social-daily-2")["name"], "Social (pixel)");

    // The Mac gets the phone's rules and keeps its own.
    let r = sync_now(&mac).await;
    assert!(
        r.changed
            .contains(&"add budget rule social-daily-2 (tighten)".to_owned()),
        "{:?}",
        r.changed
    );
    assert_eq!(limit(&mac, "social-daily"), "1h");
    assert_eq!(limit(&mac, "social-daily-2"), "30m");
    assert_eq!(limit(&mac, "video-daily"), "45m");
    let social = &bundle(&mac)["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "social")
        .unwrap()
        .clone();
    assert_eq!(
        social["matchers"].as_array().unwrap().len(),
        2,
        "both devices' matchers"
    );
    let mac_history = mac.lock().unwrap().history(None, 10).unwrap();
    assert!(mac_history.iter().any(|h| h.summary.ends_with("· synced")));

    // A loosen on the Mac waits, on the server and so on the phone.
    let looser = bundle(&mac).to_string().replace("\"30m\"", "\"2h\"");
    apply(&mac, &looser);
    assert_eq!(limit(&mac, "social-daily-2"), "30m");
    sync_now(&mac).await;
    sync_now(&phone).await;
    assert_eq!(limit(&phone, "social-daily-2"), "30m");
    assert_eq!(waiting(&phone), ["change rule social-daily-2 (loosen)"]);

    // The phone withdraws it; the Mac hears.
    let id = phone.lock().unwrap().pending().unwrap()[0].id;
    phone.lock().unwrap().cancel_pending(id).unwrap();
    sync_now(&phone).await;
    sync_now(&mac).await;
    assert!(waiting(&mac).is_empty());

    // Nothing new: nothing sent back.
    let r = sync_now(&mac).await;
    assert!(r.changed.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_change_applies_on_both_when_due() {
    let s = server().await;
    let (mac, phone) = (s.core(MAC), s.core(MAC));
    s.enroll(&mac, "biggie").await;
    sync_now(&mac).await;
    s.enroll(&phone, "pixel").await;
    sync_now(&phone).await;

    apply(&phone, &MAC.replace("limit: 1h", "limit: 3h"));
    sync_now(&phone).await;
    sync_now(&mac).await;
    assert_eq!(waiting(&mac).len(), 1);

    s.clock.advance(Duration::from_secs(25 * 3600));
    // The Mac applies it on its own, offline or not; the server agrees.
    mac.lock().unwrap().tick().unwrap();
    assert_eq!(limit(&mac, "social-daily"), "3h");
    sync_now(&mac).await;
    sync_now(&phone).await;
    assert_eq!(limit(&phone, "social-daily"), "3h");
    assert!(waiting(&phone).is_empty() && waiting(&mac).is_empty());
}
