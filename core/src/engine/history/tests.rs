//! Sharing history, against canned server answers. The server's half is in
//! `server/src/history/tests.rs`, both together in its `device_tests.rs`.

use clockblock_model::away::AwayReason;
use clockblock_model::history::{LogInfo, LogStretch, Stretch, What};
use clockblock_model::time::UnixMillis;

use super::*;
use crate::engine::sync::tests::{START, T};
use crate::engine::{ActivityReport, Deletion, Shown, SourceKind, TimelineChange, Whose};
use crate::ports::{ActivityState, Target};

const PHONE: Uuid = Uuid::from_u128(2);
const EPOCH_1: Uuid = Uuid::from_u128(11);
const EPOCH_2: Uuid = Uuid::from_u128(12);

fn yes(version: i64) -> Status {
    Status {
        detail: Some(Keep::Forever),
        titles: true,
        max_detail: Keep::Forever,
        titles_allowed: true,
        kept: Keep::Forever,
        shortens_at_ms: None,
        away: true,
        version,
        epoch: EPOCH_1,
    }
}

fn not_asked() -> Status {
    Status {
        detail: None,
        kept: Keep::Off,
        epoch: Uuid::nil(),
        ..yes(0)
    }
}

fn answer(status: Status) -> Answer {
    Answer {
        server_time_ms: 0,
        logs: vec![LogInfo {
            log: PHONE,
            name: "tupac".into(),
            platform: "android".into(),
        }],
        forget: vec![],
        stretches: vec![],
        next: status.version,
        more: false,
        status,
    }
}

/// The phone was on `app` between two seconds after [`START`].
fn on_phone(id: i64, app: &str, from: i64, to: i64) -> LogStretch {
    LogStretch {
        log: PHONE,
        stretch: Stretch {
            id,
            source: "android".into(),
            start_ms: START + from * 1000,
            end_ms: START + to * 1000,
            offset_secs: 3600,
            what: Target::app(app).into(),
            name: Some(format!("The {app} app")),
            title: None,
            url: None,
        },
    }
}

fn period(from: i64, to: i64) -> Forget {
    Forget {
        id: Uuid::new_v4(),
        log: None,
        from_ms: START + from * 1000,
        to_ms: START + to * 1000,
        target: None,
        titles_only: false,
    }
}

impl T {
    /// A sync, with what the server says about history.
    fn hears(&mut self, status: &Status) {
        let out = self.engine.sync_request().unwrap().unwrap();
        self.synced_with(&out, json!(status));
    }

    fn synced_with(&mut self, out: &crate::engine::Outgoing, history: Value) {
        let body = json!({ "version": 1, "scope": null, "history": history });
        self.answer(out, 200, body);
    }

    /// Joined to an account that shares its history.
    fn sharing() -> Self {
        let mut t = T::joined();
        t.hears(&yes(1));
        t
    }

    fn asks(&mut self) -> (HistoryOutgoing, Request) {
        let out = self.engine.history_request(None).unwrap().unwrap();
        let body = serde_json::from_value(out.body.clone()).unwrap();
        (out, body)
    }

    fn told(&mut self, out: &HistoryOutgoing, a: Answer) -> HistoryReport {
        let body = json!(a).to_string();
        self.engine.history_answer(out, Ok((200, body))).unwrap()
    }

    /// A whole exchange: what was sent, and what came of it.
    fn exchanges(&mut self, a: Answer) -> (Request, HistoryReport) {
        let (out, sent) = self.asks();
        let r = self.told(&out, a);
        (sent, r)
    }

    /// `secs` on a page or, without a title, an app.
    fn on(&mut self, what: &str, title: Option<&str>, secs: u64) {
        let target = match title {
            Some(_) => Target::domain(what),
            None => Target::app(what),
        };
        for i in 0..=secs {
            let shown = Shown {
                name: title.is_none().then(|| format!("My {what}")),
                target: target.clone(),
                title: title.map(str::to_owned),
                url: title.map(|_| format!("https://{what}/page")),
                video: None,
            };
            self.engine
                .report_activity(ActivityReport {
                    source: "mac".into(),
                    kind: SourceKind::App,
                    state: ActivityState::Active,
                    targets: vec![shown],
                    ..ActivityReport::default()
                })
                .unwrap();
            if i < secs {
                self.clock.advance(Duration::from_secs(1));
                self.engine.tick().unwrap();
            }
        }
    }

    /// `(device, what, first second, last second)` of the day's blocks.
    fn day(&mut self, whose: Whose) -> Vec<(String, String, i64, i64)> {
        let today = self.engine.today();
        let day = self.engine.timeline(today, 0, whose).unwrap();
        let blocks = day.blocks.into_iter().map(|b| {
            let what = match b.target {
                Target::App { platform_id } => platform_id,
                Target::Domain { host } => host,
            };
            let secs = |ms: i64| (ms - START) / 1000;
            let whose = match b.device.as_str() {
                "this" => "mac",
                _ => "phone",
            };
            (whose.into(), what, secs(b.start_ms), secs(b.end_ms))
        });
        blocks.collect()
    }
}

fn block(whose: &str, what: &str, from: i64, to: i64) -> (String, String, i64, i64) {
    (whose.into(), what.into(), from, to)
}

#[test]
fn nothing_goes_before_the_yes() {
    let mut t = T::new();
    t.on("mail", None, 30);
    let s = t.engine.history_status().unwrap();
    assert!(!s.supported && !s.asks && !s.sharing);
    assert!(t.engine.history_request(None).unwrap().is_none());

    // An older server says nothing about it.
    let mut t = T::joined();
    t.on("mail", None, 30);
    let s = t.engine.history_status().unwrap();
    assert!(!s.supported && !s.asks && s.outdated);

    t.hears(&not_asked());
    let s = t.engine.history_status().unwrap();
    assert!(s.supported && s.asks && !s.sharing && !s.waiting && !s.outdated);
    assert!(!t.engine.history_due().unwrap());
    let (_, sent) = t.asks();
    assert_eq!((sent.stretches.len(), sent.forget.len()), (0, 0));
    // Nor is there a question the admin has answered.
    let mut t = T::joined();
    t.hears(&Status {
        max_detail: Keep::Off,
        ..not_asked()
    });
    assert!(!t.engine.history_status().unwrap().asks);
}

#[test]
fn the_choice_goes_first_then_what_was_recorded_before_it() {
    let mut t = T::joined();
    t.on("mail", None, 30);
    t.on("bsky.app", Some("Hello"), 30);
    t.hears(&not_asked());
    let choice = Configure {
        titles: Some(false),
        ..Configure::default()
    };
    let out = t.engine.history_request(Some(choice)).unwrap().unwrap();
    assert_eq!(out.body["configure"], json!({ "titles": false }));
    assert_eq!(out.body["stretches"], json!([]));
    let without = Status {
        titles: false,
        ..yes(1)
    };
    assert!(t.told(&out, answer(without.clone())).again);
    assert!(t.engine.history_due().unwrap());

    let (sent, r) = t.exchanges(answer(without));
    assert!(!r.again);
    let [page, mail] = sent.stretches.as_slice() else {
        panic!("{:?}", sent.stretches)
    };
    assert_eq!(page.what, Target::domain("bsky.app").into());
    assert_eq!((&page.title, &page.url), (&None, &None), "not shared");
    assert_eq!(mail.name.as_deref(), Some("My mail"));
    let s = t.engine.history_status().unwrap();
    assert!(s.sharing && !s.asks && !s.waiting);
}

#[test]
fn exchanges_every_five_minutes_if_there_is_something() {
    let mut t = T::sharing();
    assert!(t.engine.history_due().unwrap(), "the version is news");
    t.exchanges(answer(yes(1)));
    assert!(!t.engine.history_due().unwrap());
    t.clock.advance(Duration::from_secs(301));
    t.engine.tick().unwrap();
    assert!(!t.engine.history_due().unwrap(), "nothing new");
    t.on("mail", None, 10);
    t.engine.flush().unwrap();
    assert!(t.engine.history_due().unwrap());
    let (sent, _) = t.exchanges(answer(yes(2)));
    assert_eq!((sent.after, sent.stretches.len()), (1, 1));
    // It went on since: the same stretch, longer.
    t.on("mail", None, 10);
    t.engine.flush().unwrap();
    assert!(!t.engine.history_due().unwrap(), "not that soon");
    let (again, _) = t.exchanges(answer(yes(3)));
    assert_eq!(again.stretches[0].id, sent.stretches[0].id);
    assert!(again.stretches[0].end_ms > sent.stretches[0].end_ms);

    // Something on another device.
    t.hears(&yes(4));
    assert!(!t.engine.history_due().unwrap());
    t.clock.advance(Duration::from_secs(301));
    assert!(t.engine.history_due().unwrap());
    // Set back by a day: no reason to wait for one.
    t.clock.set_wall(UnixMillis(START - 86_400_000));
    assert!(t.engine.history_due().unwrap());
}

#[test]
fn waits_longer_while_the_server_is_away() {
    let mut t = T::sharing();
    for wait in [30, 60, 120, 240, 300, 300] {
        assert!(t.engine.history_due().unwrap());
        let (out, _) = t.asks();
        assert!(!t.engine.history_due().unwrap(), "one at a time");
        assert!(t.engine.history_request(None).unwrap().is_none());
        let r = t
            .engine
            .history_answer(&out, Err("no route".into()))
            .unwrap();
        assert_eq!(r.outcome, SyncOutcome::Offline);
        t.clock.advance(Duration::from_secs(wait - 1));
        assert!(!t.engine.history_due().unwrap(), "{wait}");
        t.clock.advance(Duration::from_secs(1));
    }
    let s = t.engine.history_status().unwrap();
    assert_eq!(s.last_error.as_deref(), Some("no route"));
    let (out, _) = t.asks();
    let body = json!({ "error": "revoked", "message": "gone" }).to_string();
    let r = t.engine.history_answer(&out, Ok((401, body))).unwrap();
    assert_eq!(r.message.as_deref(), Some("gone"));
    assert!(t.engine.enrolled().unwrap(), "the next sync sees to it");
    t.exchanges(answer(yes(1)));
    assert_eq!(t.engine.history_status().unwrap().last_error, None);
}

#[test]
fn every_device_in_one_day() {
    let mut t = T::sharing();
    t.on("mail", None, 100);
    let mut a = answer(yes(5));
    a.stretches = vec![on_phone(1, "maps", 50, 150), on_phone(2, "maps", 200, 230)];
    t.exchanges(a.clone());
    let phone = Whose::Other(PHONE);
    let mail = block("mac", "mail", 0, 100);
    let maps = block("phone", "maps", 50, 230);
    assert_eq!(t.day(Whose::All), [mail.clone(), maps.clone()]);
    assert_eq!(t.day(Whose::This), [mail]);
    assert_eq!(t.day(phone), std::slice::from_ref(&maps));
    assert!(t.engine.timeline(0, 0, Whose::Other(EPOCH_1)).is_err());

    // At once on both: counted once.
    let today = t.engine.today();
    let day = t.engine.timeline(today, 0, Whose::All).unwrap();
    assert_eq!(day.secs, 180);
    let devices: Vec<_> = day
        .devices
        .iter()
        .map(|d| (d.name.as_str(), d.secs))
        .collect();
    assert_eq!(devices, [("biggie", 100), ("tupac", 130)]);
    assert_eq!(day.names["maps"], "The maps app");
    assert_eq!(day.names["mail"], "My mail");
    // The same answer again, and one that went on.
    a.stretches[1] = on_phone(2, "maps", 200, 260);
    t.exchanges(a);
    assert_eq!(t.day(phone), [block("phone", "maps", 50, 260)]);
}

#[test]
fn a_browser_steps_back_for_the_sites_of_its_own_device_only() {
    let mut t = T::sharing();
    let browser = "app.zen-browser.zen";
    t.on(browser, None, 100);
    let site = |log| {
        let mut s = on_phone(1, "x", 0, 100);
        s.log = log;
        s.stretch.what = Target::domain("docs.rs").into();
        s
    };
    let mut a = answer(yes(5));
    a.stretches = vec![site(PHONE)];
    t.exchanges(a);
    let today = t.engine.today();
    let day = t.engine.timeline(today, 0, Whose::All).unwrap();
    let own = day.blocks.iter().find(|b| b.device == "this").unwrap();
    assert!(!own.covered);
}

#[test]
fn deleting_here_reaches_the_server() {
    let mut t = T::sharing();
    t.on("mail", None, 100);
    let mut a = answer(yes(5));
    a.stretches = vec![on_phone(1, "maps", 0, 100)];
    t.exchanges(a.clone());

    // While an exchange is under way that brings the phone's again.
    let (out, _) = t.asks();
    let what = Deletion {
        from_ms: Some(START + 20_000),
        to_ms: Some(START + 1_000_000),
        ..Deletion::default()
    };
    assert_eq!(t.engine.delete_timeline(&what).unwrap(), 2);
    let left = [block("mac", "mail", 0, 20), block("phone", "maps", 0, 20)];
    assert_eq!(t.day(Whose::All), left);
    t.told(&out, a);
    assert_eq!(t.day(Whose::All), left);

    assert!(t.engine.history_status().unwrap().deletions_waiting);
    assert!(t.engine.history_due().unwrap(), "at once");
    let (out, sent) = t.asks();
    let [f] = sent.forget.as_slice() else {
        panic!("{:?}", sent.forget)
    };
    assert_eq!((f.log, f.from_ms), (None, START + 20_000));
    assert_eq!(f.to_ms, START + 100_000, "not what comes later");
    // Lost on the way: sent again.
    t.engine.history_answer(&out, Err("no".into())).unwrap();
    let mut a = answer(yes(6));
    a.forget = sent.forget.clone();
    let (again, r) = t.exchanges(a);
    assert_eq!(again.forget, sent.forget);
    assert!(!t.engine.history_status().unwrap().deletions_waiting);
    assert!(!r.again);
    assert!(t.asks().1.forget.is_empty());
}

#[test]
fn deleting_can_be_about_one_device() {
    let mut t = T::sharing();
    t.on("mail", None, 100);
    let mut a = answer(yes(5));
    a.stretches = vec![on_phone(1, "maps", 0, 100)];
    t.exchanges(a);
    let all_of = |whose| Deletion {
        whose,
        ..Deletion::default()
    };
    t.engine
        .delete_timeline(&all_of(Whose::Other(PHONE)))
        .unwrap();
    assert_eq!(t.day(Whose::All), [block("mac", "mail", 0, 100)]);
    t.engine.delete_timeline(&all_of(Whose::This)).unwrap();
    let (_, sent) = t.asks();
    let logs: Vec<_> = sent.forget.iter().map(|f| f.log).collect();
    assert_eq!(logs, [Some(PHONE), Some(sent.log)]);
}

#[test]
fn another_device_can_delete_here() {
    let mut t = T::sharing();
    t.on("mail", None, 100);
    let mut a = answer(yes(5));
    a.forget = vec![period(20, 50)];
    // What the server has left of the phone's comes with it.
    a.stretches = vec![on_phone(1, "maps", 0, 20)];
    t.exchanges(a);
    // Recording goes on, and nothing of it is lost.
    t.on("mail", None, 30);
    let mail: Vec<_> = t
        .engine
        .store
        .stretches(0, i64::MAX)
        .unwrap()
        .into_iter()
        .filter(|r| r.log == crate::store::THIS)
        .map(|r| ((r.start_ms - START) / 1000, (r.end_ms - START) / 1000))
        .collect();
    t.engine.flush().unwrap();
    assert_eq!(mail[..2], [(0, 20), (50, 100)]);
    let today = t.engine.today();
    let day = t.engine.timeline(today, 0, Whose::This).unwrap();
    assert_eq!(day.secs, 100);
}

#[test]
fn leaving_takes_the_other_devices_history_along() {
    let mut t = T::sharing();
    t.on("mail", None, 100);
    let mut a = answer(yes(5));
    a.stretches = vec![on_phone(1, "maps", 0, 100)];
    let (first, _) = t.exchanges(a);
    t.engine.leave_sync().unwrap();
    assert_eq!(t.day(Whose::All), [block("mac", "mail", 0, 100)]);
    let s = t.engine.history_status().unwrap();
    assert!(!s.supported && !s.outdated && s.devices.is_empty());
    // Deleted meanwhile, here: the server still has it.
    t.engine
        .delete_timeline(&Deletion {
            to_ms: Some(START + 10_000),
            ..Deletion::default()
        })
        .unwrap();

    // Back on the same account: as the same, and nothing sent twice.
    t.enroll_as("u1");
    t.hears(&yes(5));
    let (sent, _) = t.exchanges(answer(yes(6)));
    assert_eq!((sent.log, sent.after), (first.log, 0));
    assert_eq!(sent.stretches.len(), 0);
    assert_eq!(sent.forget.len(), 1);
    assert_eq!(sent.forget[0].log, Some(sent.log), "speaks for itself only");

    // On another account: all of it, and nobody else's deletions.
    t.engine
        .delete_timeline(&Deletion {
            from_ms: Some(START + 90_000),
            ..Deletion::default()
        })
        .unwrap();
    t.engine.leave_sync().unwrap();
    t.enroll_as("u2");
    t.hears(&yes(1));
    let (_, sent) = t.asks();
    assert_eq!((sent.stretches.len(), sent.forget.len()), (1, 0));
}

#[test]
fn an_answer_for_a_left_account_is_dropped() {
    let mut t = T::sharing();
    let (out, _) = t.asks();
    t.engine.leave_sync().unwrap();
    let mut a = answer(yes(5));
    a.stretches = vec![on_phone(1, "maps", 0, 100)];
    assert_eq!(t.told(&out, a).outcome, SyncOutcome::Failed);
    assert!(t.day(Whose::All).is_empty());
}

#[test]
fn sends_again_when_the_server_wants_more() {
    let mut t = T::sharing();
    t.on("mail", None, 100);
    t.exchanges(answer(yes(1)));
    let (sent, _) = t.exchanges(answer(yes(1)));
    assert!(sent.stretches.is_empty());
    // A sync asked before the last exchange says how things were then.
    let old = t.engine.sync_request().unwrap().unwrap();
    let new = Status {
        epoch: EPOCH_2,
        ..yes(2)
    };
    assert!(t.exchanges(answer(new.clone())).1.again);
    t.synced_with(&old, json!(yes(1)));
    let (sent, r) = t.exchanges(answer(new));
    assert_eq!(sent.stretches.len(), 1);
    assert!(!r.again);
}

#[test]
fn off_sends_nothing_and_the_copies_go_with_the_servers() {
    let mut t = T::sharing();
    t.on("mail", None, 100);
    let mut a = answer(yes(5));
    a.stretches = vec![on_phone(1, "maps", 0, 100)];
    t.exchanges(a);
    t.on("mail", None, 10);
    // Turned off on another device while this was on its way.
    let (out, sent) = t.asks();
    assert_eq!(sent.stretches.len(), 1);
    let off = Status {
        detail: Some(Keep::Off),
        ..yes(6)
    };
    t.told(&out, answer(off.clone()));
    assert!(t.asks().1.stretches.is_empty());
    assert!(!t.engine.history_status().unwrap().sharing);
    assert_eq!(t.day(Whose::All).len(), 2, "it can still be put back");
    t.hears(&Status {
        kept: Keep::Off,
        ..off
    });
    assert_eq!(t.day(Whose::All), [block("mac", "mail", 0, 110)]);
    assert!(
        t.engine.store.any_unsent(true, None).unwrap(),
        "in case it is put back"
    );
}

#[test]
fn copies_follow_this_devices_limit() {
    let mut t = T::sharing();
    let keep = |keep| TimelineChange {
        keep: Some(keep),
        ..TimelineChange::default()
    };
    t.engine.set_timeline(keep(Keep::Days(30))).unwrap();
    let day = 86_400;
    let mut a = answer(yes(5));
    a.stretches = vec![
        on_phone(1, "maps", -40 * day, -40 * day + 60),
        on_phone(2, "maps", -20 * day, -20 * day + 60),
    ];
    let (sent, _) = t.exchanges(a);
    assert_eq!(sent.since_ms, Some(START - 30 * 86_400_000));
    assert_eq!(t.engine.store.count_stretches().unwrap(), 1);
    // More is wanted now: from the start again.
    t.engine.set_timeline(keep(Keep::Forever)).unwrap();
    assert!(t.engine.history_due().unwrap());
    let (_, sent) = t.asks();
    assert_eq!((sent.after, sent.since_ms), (0, None));
}

/// Locked or not, for `secs`.
fn locked(t: &mut T, away: Option<AwayReason>, secs: u64) {
    for i in 0..=secs {
        t.engine
            .report_activity(ActivityReport {
                source: "mac".into(),
                away,
                idle_ms: Some(0),
                ..ActivityReport::default()
            })
            .unwrap();
        if i < secs {
            t.clock.advance(Duration::from_secs(1));
            t.engine.tick().unwrap();
        }
    }
    t.engine.flush().unwrap();
}

#[test]
fn time_away_that_goes_on_is_no_news() {
    let mut t = T::sharing();
    t.on("mail", None, 10);
    locked(&mut t, Some(AwayReason::Locked), 60);
    let away = |r: &Request| r.stretches.iter().filter(|s| s.what.is_away()).count();
    // Sent along with the rest, as far as it is.
    assert!(t.engine.history_due().unwrap());
    let (sent, _) = t.exchanges(answer(yes(1)));
    assert_eq!((sent.away, sent.stretches.len(), away(&sent)), (true, 2, 1));
    let first = sent.stretches.iter().find(|s| s.what.is_away()).unwrap();
    // It began just after an input.
    assert_eq!(first.end_ms - first.start_ms, 59_999);
    // A phone on the table doesn't wake up for it.
    locked(&mut t, Some(AwayReason::Locked), 900);
    assert!(!t.engine.history_due().unwrap());
    assert!(!t.engine.history_status().unwrap().waiting);
    locked(&mut t, None, 1);
    assert!(t.engine.history_due().unwrap());
    let (sent, _) = t.exchanges(answer(yes(1)));
    let whole = &sent.stretches[0];
    assert_eq!((whole.id, whole.start_ms), (first.id, first.start_ms));
    assert_eq!(whole.end_ms - whole.start_ms, 959_999);
}

#[test]
fn an_old_server_gets_no_time_away() {
    let mut t = T::sharing();
    let old = |version| Status {
        away: false,
        ..yes(version)
    };
    t.hears(&old(1));
    t.on("mail", None, 10);
    locked(&mut t, Some(AwayReason::ScreenOff), 60);
    locked(&mut t, None, 1);
    let (sent, _) = t.exchanges(answer(old(1)));
    assert_eq!(sent.stretches.len(), 1);
    assert!(!t.engine.history_status().unwrap().waiting);
    // Updated: it gets what waited.
    t.hears(&yes(1));
    let (sent, _) = t.exchanges(answer(yes(1)));
    assert_eq!(sent.stretches.len(), 1);
    assert_eq!(sent.stretches[0].what, What::Away(AwayReason::ScreenOff));
}

#[test]
fn the_others_time_away_is_cut_out_and_shown() {
    let mut t = T::sharing();
    let mut a = answer(yes(3));
    a.stretches = vec![on_phone(1, "chat", -3600, -600), {
        let mut gone = on_phone(2, "", -1800, -1200);
        gone.stretch.what = What::Away(AwayReason::NoInput);
        gone.stretch.name = None;
        gone
    }];
    t.exchanges(a);
    let today = t.engine.today();
    let whose = Whose::Other(PHONE);
    let day = t.engine.timeline(today, 0, whose).unwrap();
    assert_eq!((day.secs, day.blocks.len()), (2400, 2));
    let away: Vec<_> = day.away.iter().map(|b| (b.reason, b.secs)).collect();
    assert_eq!(away, [(AwayReason::NoInput, 600)]);
    let used = t.engine.screen_time(today, today, whose).unwrap();
    assert_eq!(used.total_secs, 2400);
    // Of all of them at once it would say little.
    let all = t.engine.timeline(today, 0, Whose::All).unwrap();
    assert!(all.away.is_empty());
}
