//! End to end: real device cores share their history over HTTP through this
//! server. One fake clock for all.

use std::collections::BTreeMap;
use std::time::Duration;

use clockblock_core::engine::{ActivityReport, Deletion, Shown, SourceKind, Whose};
use clockblock_core::ports::ActivityState;
use clockblock_core::sync;
use clockblock_model::target::Target;
use clockblock_model::time::Clock;
use serde_json::{Value, json};

use crate::scope::device_tests::{Core, MAC, Server, server, sync_now};

async fn ask(core: &Core, method: &'static str, params: Value) -> Value {
    let core = core.clone();
    let reply = tokio::task::spawn_blocking(move || {
        sync::call(&core, method, &params).expect("a method that reaches the server")
    });
    reply.await.unwrap().unwrap().result
}

/// What a device does every few seconds.
async fn tick(core: &Core) {
    ask(core, "sync.tick", Value::Null).await;
}

async fn exchange(core: &Core) {
    sync_now(core).await;
    let r = ask(core, "history.sync", Value::Null).await;
    assert_eq!(r["outcome"], "synced", "{r}");
}

fn status(core: &Core) -> Value {
    json!(core.lock().unwrap().history_status().unwrap())
}

/// `secs` on a page, reported every second; `false` is nothing in front.
/// Whoever is on it stays on it, as long as no time passes.
fn use_all(s: &Server, on: &[(&Core, bool)], page: &str, secs: u64) {
    for i in 0..=secs {
        for (core, active) in on {
            let shown = Shown {
                title: Some(format!("About {page}")),
                url: Some(format!("https://{page}/a?b")),
                ..Shown::from(Target::domain(page))
            };
            let mut e = core.lock().unwrap();
            e.report_activity(ActivityReport {
                source: "zen".into(),
                kind: SourceKind::Browser,
                state: ActivityState::Active,
                targets: if *active { vec![shown] } else { vec![] },
                ..ActivityReport::default()
            })
            .unwrap();
            e.tick().unwrap();
        }
        if i < secs {
            s.clock.advance(Duration::from_secs(1));
        }
    }
}

/// The page stays in front, and nobody touches the device.
fn leave_all(s: &Server, on: &[(&Core, bool)], page: &str, secs: u64) {
    for i in 1..=secs {
        s.clock.advance(Duration::from_secs(1));
        for (core, active) in on {
            let mut e = core.lock().unwrap();
            if i % 5 == 0 || i == secs {
                let shown = Shown {
                    title: Some(format!("About {page}")),
                    url: Some(format!("https://{page}/a?b")),
                    ..Shown::from(Target::domain(page))
                };
                e.report_activity(ActivityReport {
                    source: "zen".into(),
                    kind: SourceKind::Browser,
                    targets: if *active { vec![shown] } else { vec![] },
                    idle_ms: Some(i * 1000),
                    ..ActivityReport::default()
                })
                .unwrap();
            }
            e.tick().unwrap();
        }
    }
}

fn stop(core: &Core) {
    let mut e = core.lock().unwrap();
    e.report_activity(ActivityReport {
        source: "zen".into(),
        kind: SourceKind::Browser,
        state: ActivityState::Afk,
        targets: vec![],
        ..ActivityReport::default()
    })
    .unwrap();
}

/// The day on a device: per device's name, `(what, seconds, seconds with a
/// title)` by block, and its time in all.
type Day = BTreeMap<String, (Vec<(String, i64, i64, u64, u64)>, u64)>;

fn day(core: &Core) -> Day {
    let mut e = core.lock().unwrap();
    let today = e.today();
    let day = e.timeline(today, 0, Whose::All).unwrap();
    day.devices
        .iter()
        .map(|d| {
            let mut blocks: Vec<_> = day
                .blocks
                .iter()
                .filter(|b| b.device == d.id)
                .map(|b| {
                    let Target::Domain { host } = &b.target else {
                        panic!("{b:?}")
                    };
                    let titled = b.lines.iter().map(|l| l.secs).sum();
                    (host.clone(), b.start_ms, b.end_ms, b.secs, titled)
                })
                .collect();
            blocks.sort();
            (d.name.clone(), (blocks, d.secs))
        })
        .collect()
}

fn secs(day: &Day, device: &str) -> u64 {
    day.get(device).map_or(0, |(_, secs)| *secs)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_device_shows_what_every_device_did() {
    let s = server().await;
    let (mac, phone) = (s.core(MAC), s.core(MAC));
    // From before there was a server.
    use_all(&s, &[(&mac, true)], "a.org", 60);
    stop(&mac);
    s.enroll(&mac, "biggie").await;
    s.enroll(&phone, "tupac").await;
    tick(&mac).await;
    tick(&phone).await;
    assert_eq!(status(&mac)["asks"], true);
    use_all(&s, &[(&phone, true)], "b.org", 30);
    stop(&phone);
    for core in [&mac, &phone] {
        s.clock.advance(Duration::from_secs(400));
        tick(core).await;
    }
    assert!(!day(&mac).contains_key("tupac"), "nobody said yes");

    // Yes, on the phone. The Mac hears with its next sync.
    let st = ask(&phone, "history.configure", json!({})).await;
    assert_eq!(
        (&st["detail"], &st["sharing"]),
        (&json!("forever"), &json!(true))
    );
    for core in [&phone, &mac, &phone] {
        s.clock.advance(Duration::from_secs(31));
        tick(core).await;
    }
    s.clock.advance(Duration::from_secs(301));
    tick(&phone).await;
    let both = day(&mac);
    assert_eq!((secs(&both, "biggie"), secs(&both, "tupac")), (60, 30));
    assert_eq!(day(&phone), both);
    assert_eq!(status(&mac)["devices"][0]["name"], "tupac");
    assert_eq!(status(&mac)["waiting"], false);

    // Off: the phone's copy of the Mac's day goes a day later.
    ask(&mac, "history.configure", json!({ "detail": "off" })).await;
    s.clock.advance(Duration::from_secs(25 * 3600));
    {
        let db = &mut s.state.pool.get().await.unwrap();
        let now = s.clock.now().wall;
        let gone = super::prune(db, now, &s.state.history).await.unwrap();
        assert_eq!(gone, 2);
    }
    tick(&phone).await;
    assert_eq!(
        phone.lock().unwrap().timeline_settings().unwrap().stretches,
        1
    );

    // Leaving: what is one's own stays.
    let e = &mut mac.lock().unwrap();
    e.leave_sync().unwrap();
    assert_eq!(e.timeline_settings().unwrap().stretches, 1);
}

/// Small and repeatable: which way things go is all that matters.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

/// Three devices record, delete and exchange in any order, one or the other
/// offline. In the end all show the same: every second recorded that nobody
/// deleted, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn however_it_goes_all_devices_agree() {
    let mut runs = Vec::new();
    for seed in 1..=6 {
        runs.push(tokio::spawn(one_life(seed)));
    }
    for r in runs {
        r.await.unwrap();
    }
}

async fn one_life(seed: u64) {
    let s = server().await;
    let names = ["biggie", "tupac", "nas"];
    let cores: Vec<Core> = names.iter().map(|_| s.core(MAC)).collect();
    for (core, name) in cores.iter().zip(names) {
        s.enroll(core, name).await;
        sync_now(core).await;
    }
    ask(&cores[0], "history.configure", json!({})).await;
    for core in &cores {
        exchange(core).await;
    }
    let mut dice = Dice(seed);
    let begin = s.clock.now().wall.0 / 1000;
    let now = || s.clock.now().wall.0 / 1000 - begin;
    // Per device: the seconds it recorded, and whether their title is left.
    let mut truth: Vec<BTreeMap<i64, bool>> = vec![BTreeMap::new(); 3];
    // Per device: when nobody touched it, a minute or longer.
    let mut away: Vec<Vec<(i64, i64)>> = vec![Vec::new(); 3];
    for _ in 0..70 {
        let i = dice.roll(3) as usize;
        match dice.roll(11) {
            10 => {
                let on: Vec<(&Core, bool)> = cores.iter().map(|c| (c, dice.roll(3) > 0)).collect();
                use_all(&s, &on, "c.org", 1);
                let from = now();
                leave_all(&s, &on, "c.org", 1 + dice.roll(400));
                let to = now();
                for ((t, away), (_, on)) in truth.iter_mut().zip(&mut away).zip(&on) {
                    if *on {
                        t.extend((from - 1..to).map(|sec| (sec, true)));
                    }
                    if to - from >= 60 {
                        away.push((from, to));
                    }
                }
                // Someone is back.
                use_all(&s, &on, "c.org", 1);
                for (t, (_, on)) in truth.iter_mut().zip(&on) {
                    if *on {
                        t.insert(to, true);
                    }
                }
                cores.iter().for_each(stop);
                s.clock.advance(Duration::from_secs(60));
            }
            0..=3 => {
                let on: Vec<(&Core, bool)> = cores.iter().map(|c| (c, dice.roll(2) == 0)).collect();
                let page = ["a.org", "b.org"][dice.roll(2) as usize];
                let from = now();
                use_all(&s, &on, page, 2 + dice.roll(40));
                for (t, (_, on)) in truth.iter_mut().zip(&on) {
                    if *on {
                        t.extend((from..now()).map(|sec| (sec, true)));
                    }
                }
                // Or straight on, with what happens now in between.
                if dice.roll(3) > 0 {
                    cores.iter().for_each(stop);
                    s.clock.advance(Duration::from_secs(1 + dice.roll(200)));
                }
            }
            4 | 5 => {
                let from = dice.roll(now().max(1) as u64) as i64;
                let to = from + 1 + dice.roll(60) as i64;
                let titles_only = dice.roll(3) == 0;
                // One device's or everyone's.
                let whose = if dice.roll(3) == 0 {
                    Whose::This
                } else {
                    Whose::All
                };
                let ms = |sec: i64| Some((begin + sec) * 1000);
                cores[i]
                    .lock()
                    .unwrap()
                    .delete_timeline(&Deletion {
                        whose,
                        from_ms: ms(from),
                        to_ms: ms(to),
                        target: None,
                        titles_only,
                    })
                    .unwrap();
                let gone = from..to.min(now());
                for (n, t) in truth.iter_mut().enumerate() {
                    if whose == Whose::All || n == i {
                        if titles_only {
                            t.iter_mut()
                                .filter(|(sec, _)| gone.contains(sec))
                                .for_each(|(_, title)| *title = false);
                        } else {
                            t.retain(|sec, _| !gone.contains(sec));
                            let left = |(a, b): (i64, i64)| {
                                [(a, b.min(gone.start)), (a.max(gone.end), b)]
                                    .into_iter()
                                    .filter(|(a, b)| a < b)
                            };
                            let parts: Vec<_> = away[n].drain(..).flat_map(left).collect();
                            away[n] = parts;
                        }
                    }
                }
            }
            6 => {
                // Without titles for a while; the server wants them later.
                let titles = json!({ "titles": dice.roll(2) == 0 });
                ask(&cores[i], "history.configure", titles).await;
            }
            _ => exchange(&cores[i]).await,
        }
    }
    // Everyone online again, with titles.
    ask(&cores[0], "history.configure", json!({ "titles": true })).await;
    for _ in 0..3 {
        for core in &cores {
            exchange(core).await;
        }
    }
    let seen: Vec<Day> = cores.iter().map(day).collect();
    assert_eq!(seen[0], seen[1], "seed {seed}");
    assert_eq!(seen[0], seen[2], "seed {seed}");
    for (t, away) in truth.iter_mut().zip(&away) {
        for (a, b) in away.iter().filter(|(a, b)| b - a >= 180) {
            t.retain(|sec, _| !(a..b).contains(&sec));
        }
    }
    for (name, t) in names.iter().zip(&truth) {
        let (blocks, secs) = &seen[0][*name];
        let sum = |f: fn(&(String, i64, i64, u64, u64)) -> u64| blocks.iter().map(f).sum::<u64>();
        let titled = t.values().filter(|title| **title).count() as u64;
        assert_eq!(*secs, t.len() as u64, "seed {seed}, {name}");
        assert_eq!(sum(|b| b.3), *secs, "seed {seed}, {name}: twice");
        assert_eq!(sum(|b| b.4), titled, "seed {seed}, {name}: titles");
    }
}
