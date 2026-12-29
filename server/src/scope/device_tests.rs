//! End to end: the owner's Mac and phone, as real device cores, enroll and
//! sync over HTTP through this server. One fake clock for all three.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use clockblock_core::engine::{
    ActivityReport, Engine, EngineConfig, Shown, SourceKind, SyncOutcome, SyncReport,
};
use clockblock_core::ports::ActivityState;
use clockblock_core::store::Store;
use clockblock_core::sync;
use clockblock_model::level::Level;
use clockblock_model::target::Target;
use clockblock_model::time::{Clock, FakeClock};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::audit::Actor;
use crate::directory::{DEFAULT_CODE_TTL, create_user, issue_code};
use crate::{AppState, testing};

pub(crate) type Core = Arc<Mutex<Engine>>;

pub(crate) const MAC: &str = r#"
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

pub(crate) struct Server {
    url: String,
    pub(crate) state: AppState,
    pub(crate) clock: Arc<FakeClock>,
    stop: Option<oneshot::Sender<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

pub(crate) async fn server() -> Server {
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

    pub(crate) fn core(&self, bundle: &str) -> Core {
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

    pub(crate) async fn enroll(&self, core: &Core, name: &str) {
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
pub(crate) async fn sync_now(core: &Core) -> SyncReport {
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

// ---- combined budgets (ADR 0042) --------------------------------------------------

const ONE_HOUR: &str = r#"
format: clockblock.bundle/v1
categories:
  - id: social
    matchers: [ { kind: domain, pattern: bsky.app } ]
rules:
  - id: social-daily
    type: budget
    spec: { targets: [ { category: social } ], limit: 1h, levels: strict }
"#;

const STEP: Duration = Duration::from_secs(5);

/// A device in a simulation: what it shows, and whether it has a network.
struct Sim<'a> {
    core: &'a Core,
    on_social: bool,
    online: bool,
}

fn using(core: &Core) -> Sim<'_> {
    Sim {
        core,
        on_social: true,
        online: true,
    }
}

fn idle(core: &Core) -> Sim<'_> {
    Sim {
        on_social: false,
        ..using(core)
    }
}

fn offline(sim: Sim<'_>) -> Sim<'_> {
    Sim {
        online: false,
        ..sim
    }
}

fn show(core: &Core, social: bool) {
    let targets = if social {
        vec![Target::domain("bsky.app").into()]
    } else {
        vec![]
    };
    let report = ActivityReport {
        source: "sim".into(),
        kind: SourceKind::Browser,
        state: ActivityState::Active,
        targets,
        ..ActivityReport::default()
    };
    core.lock().unwrap().report_activity(report).unwrap();
}

/// Minutes pass, with each device ticking and syncing on its own schedule,
/// as the daemon and the app do.
async fn pass(s: &Server, minutes: u64, devices: &[Sim<'_>]) {
    for d in devices {
        show(d.core, d.on_social);
    }
    for _ in 0..minutes * 60 / STEP.as_secs() {
        s.clock.advance(STEP);
        for d in devices {
            show(d.core, d.on_social);
            d.core.lock().unwrap().tick().unwrap();
            if d.online && d.core.lock().unwrap().sync_due().unwrap() {
                sync_now(d.core).await;
            }
        }
    }
    for d in devices {
        show(d.core, false);
    }
}

/// `(used, of which elsewhere)` in minutes, rounded: devices are up to two
/// syncs behind each other.
fn used(core: &Core) -> (u64, u64) {
    let b = core.lock().unwrap().status().budgets[0].clone();
    let round = |s: u64| (s + 30) / 60;
    (round(b.used_secs), round(b.elsewhere_secs))
}

fn blocked(core: &Core) -> bool {
    let e = core.lock().unwrap();
    e.desired_state().level_for(&Target::domain("bsky.app")) == Level::Block
}

async fn two(s: &Server) -> (Core, Core) {
    let (mac, phone) = (s.core(ONE_HOUR), s.core(ONE_HOUR));
    s.enroll(&mac, "biggie").await;
    sync_now(&mac).await;
    s.enroll(&phone, "tupac").await;
    sync_now(&phone).await;
    (mac, phone)
}

/// design.md §8, scenario 1.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_hour_is_one_hour_on_both() {
    let s = server().await;
    let (mac, phone) = two(&s).await;
    pass(&s, 40, &[idle(&mac), using(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!(used(&mac), (40, 40));
    assert_eq!(used(&phone), (40, 0));
    pass(&s, 19, &[using(&mac), idle(&phone)]).await;
    assert!(!blocked(&mac) && !blocked(&phone));
    pass(&s, 2, &[using(&mac), idle(&phone)]).await;
    assert!(blocked(&mac) && blocked(&phone));

    // A new day for both.
    s.clock.advance(Duration::from_secs(24 * 3600));
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((used(&mac), used(&phone)), ((0, 0), (0, 0)));
    assert!(!blocked(&mac) && !blocked(&phone));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn time_on_both_at_once_counts_once() {
    let s = server().await;
    let (mac, phone) = two(&s).await;
    pass(&s, 30, &[using(&mac), using(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((used(&mac), used(&phone)), ((30, 0), (30, 0)));
    pass(&s, 10, &[using(&mac), idle(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((used(&mac), used(&phone)), ((40, 0), (40, 10)));
}

/// design.md §8, scenario 2 (without the debt).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_time_is_added_when_the_phone_is_back() {
    let s = server().await;
    let (mac, phone) = two(&s).await;
    pass(&s, 30, &[using(&mac), idle(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    // On a plane: the phone goes on from the last total it heard…
    pass(&s, 20, &[idle(&mac), offline(using(&phone))]).await;
    assert_eq!(used(&phone), (50, 30));
    // …and the Mac doesn't know. Five of its minutes are at the same time.
    assert_eq!(used(&mac), (30, 0));
    pass(&s, 5, &[using(&mac), offline(using(&phone))]).await;
    pass(&s, 10, &[using(&mac), offline(idle(&phone))]).await;
    assert_eq!((used(&mac), used(&phone)), ((45, 0), (55, 30)));
    assert!(!blocked(&mac) && !blocked(&phone));
    // Landed: 30 + 25 on the phone + 15 on the Mac, 5 of them together.
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((used(&mac), used(&phone)), ((65, 20), (65, 40)));
    assert!(blocked(&mac) && blocked(&phone));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enrolling_again_counts_nothing_twice() {
    let s = server().await;
    let (mac, phone) = two(&s).await;
    pass(&s, 20, &[idle(&mac), using(&phone)]).await;
    phone.lock().unwrap().leave_sync().unwrap();
    pass(&s, 5, &[idle(&mac), offline(using(&phone))]).await;
    s.enroll(&phone, "tupac again").await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((used(&mac), used(&phone)), ((25, 25), (25, 0)));
}

/// Time earned on one device counts on the other, and devices add up before
/// the rule divides (ADR 0046).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn useful_time_on_both_earns_together() {
    let s = server().await;
    // What `using` shows is what earns here, for a budget on something else.
    let bundle = r#"
format: clockblock.bundle/v1
rules:
  - id: video
    type: budget
    spec: { targets: [ { domain: youtube.com } ], limit: 30m }
  - id: reading
    type: earning
    spec: { budget: video, targets: [ { domain: bsky.app } ], every: 20m, gives: 10m, at_most: 1h }
"#;
    let (mac, phone) = (s.core(bundle), s.core(bundle));
    s.enroll(&mac, "biggie").await;
    sync_now(&mac).await;
    s.enroll(&phone, "tupac").await;
    sync_now(&phone).await;
    let limit = |c: &Core| c.lock().unwrap().status().budgets[0].limit_secs / 60;
    // Earning is looser: it waits a day, also in a first import.
    s.clock.advance(Duration::from_secs(24 * 3600));
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    pass(&s, 12, &[using(&mac), idle(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((limit(&mac), limit(&phone)), (30, 30));
    pass(&s, 10, &[idle(&mac), using(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((limit(&mac), limit(&phone)), (40, 40));
}

/// What is left over stays on every device, also on one that wasn't there when
/// it was earned (ADR 0053).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kept_time_is_the_same_everywhere() {
    let s = server().await;
    let bundle = r#"
format: clockblock.bundle/v1
rules:
  - id: video
    type: budget
    spec: { targets: [ { domain: youtube.com } ], limit: 30m }
  - id: reading
    type: earning
    spec: { budget: video, targets: [ { domain: bsky.app } ], every: 10m, gives: 10m, at_most: 1h, keep: 15m }
"#;
    let (mac, phone, tablet) = (s.core(bundle), s.core(bundle), s.core(bundle));
    s.enroll(&mac, "biggie").await;
    sync_now(&mac).await;
    s.enroll(&phone, "tupac").await;
    sync_now(&phone).await;
    let limit = |c: &Core| c.lock().unwrap().status().budgets[0].limit_secs / 60;
    let day = Duration::from_secs(24 * 3600);
    s.clock.advance(day);
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    pass(&s, 12, &[using(&mac), idle(&phone)]).await;
    pass(&s, 10, &[idle(&mac), using(&phone)]).await;
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    assert_eq!((limit(&mac), limit(&phone)), (50, 50));
    s.clock.advance(day * 3);
    s.enroll(&tablet, "nas").await;
    pass(&s, 2, &[idle(&mac), idle(&phone), idle(&tablet)]).await;
    assert_eq!(
        (limit(&mac), limit(&phone), limit(&tablet)),
        (45, 45, 45),
        "15 of 20 minutes stay"
    );
}

/// 10 cards on one device and 10 on the other make 20 (ADR 0046).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn results_on_both_add_up() {
    let s = server().await;
    let bundle = r#"
format: clockblock.bundle/v1
rules:
  - id: video
    type: budget
    spec: { targets: [ { domain: youtube.com } ], limit: 30m }
  - id: anki
    type: earning
    spec: { budget: video, results: { source: anki, unit: cards }, every: 20, gives: 10m, at_most: 1h }
"#;
    let (mac, phone) = (s.core(bundle), s.core(bundle));
    s.enroll(&mac, "biggie").await;
    sync_now(&mac).await;
    s.enroll(&phone, "tupac").await;
    sync_now(&phone).await;
    let mut tokens = Vec::new();
    for c in [&mac, &phone] {
        let mut e = c.lock().unwrap();
        tokens.push(e.progress_ask("anki", "Anki", "cards").unwrap());
        e.progress_approve("anki").unwrap();
    }
    s.clock.advance(Duration::from_secs(24 * 3600));
    pass(&s, 1, &[idle(&mac), idle(&phone)]).await;
    for (c, token) in [&mac, &phone].into_iter().zip(&tokens) {
        let ids: Vec<String> = (0..10).map(|n| n.to_string()).collect();
        let r = c.lock().unwrap().progress_report("anki", token, &ids);
        assert_eq!(r.unwrap().counted, 10);
    }
    pass(&s, 2, &[idle(&mac), idle(&phone)]).await;
    for c in [&mac, &phone] {
        let b = c.lock().unwrap().status().budgets[0].clone();
        assert_eq!((b.limit_secs / 60, b.earning[0].done), (40, 20));
    }
}

/// Three videos on one device and two on the other are five (ADR 0047).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn videos_on_both_add_up() {
    let s = server().await;
    let bundle = r#"
format: clockblock.bundle/v1
rules:
  - id: shorts
    type: budget
    spec: { targets: [ { domain: youtube.com } ], limit: 5 videos }
"#;
    let (mac, phone) = (s.core(bundle), s.core(bundle));
    s.enroll(&mac, "biggie").await;
    sync_now(&mac).await;
    s.enroll(&phone, "tupac").await;
    sync_now(&phone).await;
    let watch = |c: &Core, n: u32| {
        for v in 0..n {
            let mut shown = Shown::from(Target::domain("youtube.com"));
            shown.video = Some(v.to_string());
            let r = ActivityReport {
                source: "zen".into(),
                kind: SourceKind::Browser,
                state: ActivityState::Active,
                targets: vec![shown],
                ..ActivityReport::default()
            };
            c.lock().unwrap().report_activity(r).unwrap();
        }
    };
    watch(&mac, 3);
    watch(&phone, 2);
    pass(&s, 2, &[idle(&mac), idle(&phone)]).await;
    for (c, elsewhere) in [(&mac, 2), (&phone, 3)] {
        let v = c.lock().unwrap().status().budgets[0].videos.unwrap();
        assert_eq!((v.used, v.elsewhere, v.limit), (5, elsewhere, 5));
    }
    watch(&mac, 4);
    let e = mac.lock().unwrap();
    assert_eq!(
        e.desired_state().level_for(&Target::domain("youtube.com")),
        Level::Block
    );
}
