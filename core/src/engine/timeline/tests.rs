use std::sync::Arc;

use clockblock_model::time::FakeClock;

use super::*;

/// 2026-12-14 (Monday) 10:00 in Paris (UTC+1).
const START: i64 = 1_797_238_800_000;
const DAY: i32 = 20_801;
const DAY_MS: i64 = 86_400_000;
const ZEN: &str = "app.zen-browser.zen";

struct T {
    clock: Arc<FakeClock>,
    engine: Engine,
}

fn open(store: Store, clock: &Arc<FakeClock>) -> Engine {
    let c: Arc<dyn Clock> = clock.clone();
    Engine::open(store, c, Box::new(|_| 3600), EngineConfig::default()).unwrap()
}

fn shown(target: Target, title: &str, url: &str) -> Shown {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    Shown {
        target,
        name: None,
        title: some(title),
        url: some(url),
        video: None,
    }
}

fn app(id: &str, title: &str) -> Shown {
    shown(Target::app(id), title, "")
}

fn page(url: &str, title: &str) -> Shown {
    shown(Target::domain(url), title, url)
}

impl T {
    fn new() -> Self {
        let clock = Arc::new(FakeClock::new(UnixMillis(START)));
        T {
            engine: open(Store::in_memory().unwrap(), &clock),
            clock,
        }
    }

    fn report(&mut self, source: &str, state: ActivityState, targets: Vec<Shown>) {
        let kind = if source == "zen" {
            SourceKind::Browser
        } else {
            SourceKind::App
        };
        self.engine
            .report_activity(ActivityReport {
                source: source.into(),
                kind,
                state,
                targets,
                ..ActivityReport::default()
            })
            .unwrap();
    }

    /// `secs` with this in front of the Mac, reported every second.
    fn on(&mut self, what: Shown, secs: u64) {
        self.both(vec![what], vec![], secs);
    }

    fn both(&mut self, mac: Vec<Shown>, zen: Vec<Shown>, secs: u64) {
        for i in 0..=secs {
            self.report("macos", ActivityState::Active, mac.clone());
            if !zen.is_empty() {
                self.report("zen", ActivityState::Active, zen.clone());
            }
            if i < secs {
                self.clock.advance(Duration::from_secs(1));
                self.engine.tick().unwrap();
            }
        }
    }

    fn away(&mut self, secs: u64) {
        self.report("macos", ActivityState::Afk, vec![]);
        for _ in 0..secs {
            self.clock.advance(Duration::from_secs(1));
            self.engine.tick().unwrap();
        }
    }

    fn rows(&mut self) -> Vec<StretchRow> {
        self.engine.flush().unwrap();
        self.engine.store.stretches(0, i64::MAX).unwrap()
    }

    /// `(what, title, first second, last second)` of each stretch.
    fn seen(&mut self) -> Vec<(String, String, i64, i64)> {
        self.rows()
            .into_iter()
            .filter_map(|r| {
                let what = match r.what.front()? {
                    Target::App { platform_id } => platform_id.clone(),
                    Target::Domain { host } => host.clone(),
                };
                Some((
                    what,
                    r.title.unwrap_or_default(),
                    (r.start_ms - START) / 1000,
                    (r.end_ms - START) / 1000,
                ))
            })
            .collect()
    }

    fn texts(&self) -> i64 {
        self.engine.store.count_texts()
    }
}

fn keep(k: Keep) -> TimelineChange {
    TimelineChange {
        keep: Some(k),
        ..TimelineChange::default()
    }
}

fn full(sites: &[&str]) -> TimelineChange {
    TimelineChange {
        full_addresses: Some(sites.iter().map(|s| (*s).to_owned()).collect()),
        ..TimelineChange::default()
    }
}

fn row(what: &str, title: &str, from: i64, to: i64) -> (String, String, i64, i64) {
    (what.into(), title.into(), from, to)
}

#[test]
fn records_what_was_in_front_from_start_to_end() {
    let mut t = T::new();
    t.on(app("mail", "Inbox"), 60);
    t.on(app("mail", "Holidays"), 30);
    t.away(300);
    t.on(app("notes", ""), 40);
    assert_eq!(
        t.seen(),
        [
            row("mail", "Inbox", 0, 60),
            row("mail", "Holidays", 60, 90),
            row("notes", "", 390, 430),
        ]
    );
    // Going on after a write moves the end of the same row.
    t.on(app("notes", ""), 20);
    assert_eq!(t.seen().last(), Some(&row("notes", "", 390, 450)));
    assert_eq!(t.seen().len(), 3);
}

#[test]
fn flicking_past_is_not_kept() {
    let mut t = T::new();
    t.on(app("mail", "Inbox"), 60);
    t.report("macos", ActivityState::Active, vec![app("music", "x")]);
    t.clock.advance(Duration::from_millis(700));
    t.on(app("mail", "Inbox"), 60);
    assert_eq!(t.seen(), [row("mail", "Inbox", 0, 120)]);
    // A real second on something else is.
    t.on(app("music", "x"), 1);
    t.on(app("mail", "Inbox"), 60);
    assert_eq!(
        t.seen().iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        ["mail", "music", "mail"]
    );
}

#[test]
fn a_silent_source_stops_and_a_long_stretch_is_split() {
    let mut t = T::new();
    t.on(app("mail", ""), 10);
    for _ in 0..600 {
        t.clock.advance(Duration::from_secs(1));
        t.engine.tick().unwrap();
    }
    // Only the source timeout is added.
    assert_eq!(t.seen(), [row("mail", "", 0, 30)]);

    let mut t = T::new();
    t.on(app("game", ""), 13 * 3600);
    let rows = t.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].end_ms - rows[0].start_ms, LONGEST_MS);
    assert_eq!(rows[1].start_ms, rows[0].end_ms);
    // Shown as one.
    let day = t.engine.timeline(DAY, 0, Whose::This).unwrap();
    assert_eq!(day.blocks.len(), 1);
    assert_eq!(day.blocks[0].secs, 13 * 3600);
}

#[test]
fn titles_and_addresses_lose_what_is_noise_or_secret() {
    let title = |t: &str| clean_title(t).unwrap_or_default();
    assert_eq!(title("(3) Inbox"), "Inbox");
    assert_eq!(title("[12] (99+)  Chat "), "Chat");
    assert_eq!(title("⠙ cargo build"), "cargo build");
    assert_eq!(title("✳ Claude"), "Claude");
    assert_eq!(title("(2026) A year"), "A year");
    assert_eq!(title("(draft) Letter"), "(draft) Letter");
    assert_eq!(title("(3)"), "(3)");
    assert_eq!(title("a\nb"), "a b");
    assert_eq!(title(" \u{7}"), "");
    assert_eq!(title(&"é".repeat(900)).chars().count(), TITLE_CHARS);

    let url = |u: &str| clean_url(u, false).unwrap_or_default();
    assert_eq!(
        url("https://me:pass@Example.org/A/b?token=1#x"),
        "https://example.org/A/b"
    );
    assert_eq!(url("https://example.org?q=secret"), "https://example.org");
    assert_eq!(
        url("https://example.org#access_token=1"),
        "https://example.org"
    );
    assert_eq!(
        url("https://example.org/@me/1"),
        "https://example.org/@me/1"
    );
    assert_eq!(url("file:///Users/me/x"), "");
    assert_eq!(url("about:blank"), "");
    assert_eq!(url("https://"), "");
}

#[test]
fn whole_addresses_of_chosen_sites_only() {
    let mut t = T::new();
    let video = |id: &str| {
        let url = format!("https://me:pass@www.YouTube.com/watch?v={id}#at");
        page(&url, "A lecture")
    };
    let bank = || page("https://bank.example/login?token=secret", "Bank");
    let e = &mut t.engine;
    assert!(e.full_addresses().is_empty());
    e.set_timeline(full(&["https://YouTube.com/", "youtube.com"]))
        .unwrap();
    assert_eq!(e.full_addresses(), ["youtube.com"]);
    t.on(video("Aa1"), 10);
    t.on(video("Bb2"), 10);
    t.on(bank(), 10);
    // Taken off the list while a video is open: cut at once.
    t.on(video("Cc3"), 10);
    t.engine.set_timeline(full(&[])).unwrap();
    t.clock.advance(Duration::from_secs(1));
    t.engine.tick().unwrap();
    let urls: Vec<_> = t.rows().into_iter().filter_map(|r| r.url).collect();
    assert_eq!(
        urls,
        [
            "https://www.youtube.com/watch?v=Aa1#at",
            "https://www.youtube.com/watch?v=Bb2#at",
            "https://bank.example/login",
            "https://www.youtube.com/watch?v=Cc3#at",
            "https://www.youtube.com/watch",
        ]
    );
    // A slip is refused, and changes nothing.
    t.engine.set_timeline(full(&["youtube.com"])).unwrap();
    for bad in ["youtube", "", "you tube.com", "?"] {
        assert!(t.engine.set_timeline(full(&["vimeo.com", bad])).is_err());
    }
    assert_eq!(t.engine.full_addresses(), ["youtube.com"]);
}

#[test]
fn an_address_is_no_title() {
    let mut t = T::new();
    let page = |title: &str| page("https://www.example.org/search?q=secret", title);
    t.on(page("example.org/search?q=secret"), 10);
    t.on(page("https://www.example.org/search?q=secret"), 10);
    t.on(page("www.example.org/?secret"), 10);
    assert_eq!(t.seen(), [row("www.example.org", "", 0, 30)]);
    t.on(page("example.organic"), 10);
    t.on(page("Example.org"), 10);
    let titles: Vec<_> = t.seen().into_iter().map(|r| r.1).collect();
    assert_eq!(titles, ["", "example.organic", "Example.org"]);
}

#[test]
fn a_browsers_window_title_is_never_kept() {
    let mut t = T::new();
    t.both(
        vec![app("App.Zen-Browser.Zen", "Private: secret")],
        vec![page("https://docs.rs/serde?q=secret", "serde")],
        30,
    );
    let rows = t.rows();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| { !format!("{r:?}").contains("secret") })
    );
    let site = rows.iter().find(|r| r.source == "zen").unwrap();
    assert_eq!(site.title.as_deref(), Some("serde"));
    assert_eq!(site.url.as_deref(), Some("https://docs.rs/serde"));
    assert_eq!(site.what, Target::domain("docs.rs").into());
}

#[test]
fn the_timeline_shows_blocks_with_their_titles() {
    let mut t = T::new();
    t.on(app("mail", "Inbox"), 200);
    t.on(app("mail", "Holidays"), 300);
    t.on(app("music", "Song"), 20);
    t.away(60);
    t.on(app("mail", "Inbox"), 200);
    let all = t.engine.timeline(DAY, 0, Whose::This).unwrap();
    assert_eq!((all.today, all.date.as_str()), (DAY, "2026-12-14"));
    assert_eq!(all.first_day, Some(DAY));
    assert_eq!(all.end_ms - all.start_ms, DAY_MS);
    assert_eq!(all.start_ms, START - 6 * 3_600_000); // 04:00
    assert_eq!(all.secs, 720);
    assert_eq!(all.blocks.len(), 3);
    assert_eq!((all.short_blocks, all.short_secs), (0, 0));
    // Without the short visit, mail before and after it is one block.
    let long = t.engine.timeline(DAY, 60, Whose::This).unwrap();
    assert_eq!((long.short_blocks, long.short_secs), (1, 20));
    let [mail] = long.blocks.as_slice() else {
        panic!("{:?}", long.blocks)
    };
    assert_eq!((mail.start_ms, mail.end_ms), (START, START + 780_000));
    assert_eq!(mail.secs, 700);
    let lines: Vec<_> = mail
        .lines
        .iter()
        .map(|l| (l.title.as_deref().unwrap(), l.secs))
        .collect();
    assert_eq!(lines, [("Inbox", 400), ("Holidays", 300)]);
    // Nothing on the day before.
    let before = t.engine.timeline(DAY - 1, 0, Whose::This).unwrap();
    assert_eq!((before.secs, before.blocks.len()), (0, 0));
}

#[test]
fn a_browser_steps_back_for_its_sites() {
    let mut t = T::new();
    t.both(
        vec![app(ZEN, "")],
        vec![page("https://docs.rs/serde", "serde")],
        120,
    );
    let day = t.engine.timeline(DAY, 0, Whose::This).unwrap();
    assert_eq!(day.secs, 120); // at once, counted once
    let covered: Vec<_> = day.blocks.iter().map(|b| (&b.target, b.covered)).collect();
    assert!(covered.contains(&(&Target::app(ZEN), true)));
    assert!(covered.contains(&(&Target::domain("docs.rs"), false)));
    // Without the extension the browser is all there is to show.
    let mut t = T::new();
    t.on(app(ZEN, ""), 120);
    assert!(!t.engine.timeline(DAY, 0, Whose::This).unwrap().blocks[0].covered);
}

#[test]
fn a_stretch_over_the_day_start_counts_for_both_days() {
    let mut t = T::new();
    t.clock.advance(Duration::from_secs(18 * 3600 - 600)); // 03:50
    t.on(app("game", ""), 1200);
    for day in [DAY, DAY + 1] {
        let d = t.engine.timeline(day, 0, Whose::This).unwrap();
        assert_eq!((d.secs, d.blocks[0].secs), (600, 600), "{day}");
    }
}

#[test]
fn detail_goes_on_after_a_restart() {
    let dir = std::env::temp_dir().join(format!("clockblock-test-{}", LineageId::random().0));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("core.sqlite");
    let clock = Arc::new(FakeClock::new(UnixMillis(START)));
    for _ in 0..2 {
        let mut t = T {
            engine: open(Store::open(&path).unwrap(), &clock),
            clock: clock.clone(),
        };
        t.on(app("mail", "Inbox"), 60);
        t.engine.flush().unwrap();
        t.engine.set_timeline(keep(Keep::Forever)).unwrap();
        t.engine.set_timeline(full(&["youtube.com"])).unwrap();
    }
    let mut e = open(Store::open(&path).unwrap(), &clock);
    let day = e.timeline(DAY, 0, Whose::This).unwrap();
    assert_eq!((day.blocks.len(), day.blocks[0].secs), (1, 120));
    let s = e.timeline_settings().unwrap();
    assert_eq!(s.keep, Keep::Forever);
    assert_eq!(s.full_addresses, ["youtube.com"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keeps_a_year_and_lets_the_user_choose() {
    let mut t = T::new();
    let s = t.engine.timeline_settings().unwrap();
    assert_eq!((s.keep, s.titles), (Keep::Days(365), true));
    t.on(app("mail", "Inbox"), 60);
    t.clock.advance(Duration::from_secs(364 * 86_400));
    t.on(app("notes", "New"), 60);
    assert_eq!(t.seen().len(), 2);
    t.clock.advance(Duration::from_secs(2 * 86_400));
    t.engine.tick().unwrap();
    assert_eq!(t.seen().len(), 1);
    assert_eq!(t.texts(), 1);
}

#[test]
fn a_shorter_limit_deletes_a_day_later() {
    let mut t = T::new();
    t.on(app("mail", "Inbox"), 60);
    t.clock.advance(Duration::from_secs(40 * 86_400));
    t.on(app("notes", ""), 60);
    t.engine.set_timeline(keep(Keep::Days(30))).unwrap();
    let d = t.engine.timeline_settings().unwrap().deletes.unwrap();
    assert_eq!(d.stretches, 1);
    let left = d.at_ms - t.clock.now().wall.0;
    assert_eq!(left, DAY_MS);
    t.clock.advance(Duration::from_secs(80_000));
    t.engine.tick().unwrap();
    assert_eq!(t.seen().len(), 2);
    // Put back in time: nothing goes.
    t.engine.set_timeline(keep(Keep::Days(365))).unwrap();
    assert_eq!(t.engine.timeline_settings().unwrap().deletes, None);
    t.clock.advance(Duration::from_secs(80_000));
    t.engine.tick().unwrap();
    assert_eq!(t.seen().len(), 2);
    // Off: stops at once, deletes a day later.
    t.engine.set_timeline(keep(Keep::Off)).unwrap();
    t.on(app("music", ""), 60);
    assert_eq!(t.seen().len(), 2);
    t.clock.advance(Duration::from_secs(86_400));
    t.engine.tick().unwrap();
    assert_eq!(t.seen().len(), 0);
    assert_eq!(t.engine.timeline_settings().unwrap().deletes, None);
}

#[test]
fn titles_can_be_left_out_and_deleted_alone() {
    let mut t = T::new();
    t.on(app("mail", "Inbox"), 60);
    t.engine
        .set_timeline(TimelineChange {
            titles: Some(false),
            ..TimelineChange::default()
        })
        .unwrap();
    t.clock.advance(Duration::from_secs(1));
    t.engine.tick().unwrap();
    t.on(app("mail", "Holidays"), 59);
    assert_eq!(
        t.seen(),
        [row("mail", "Inbox", 0, 60), row("mail", "", 60, 120)]
    );
    let gone = t
        .engine
        .delete_timeline(&Deletion {
            titles_only: true,
            ..Deletion::default()
        })
        .unwrap();
    assert_eq!((gone, t.texts()), (1, 0));
    assert_eq!(t.seen(), [row("mail", "", 0, 60), row("mail", "", 60, 120)]);
}

#[test]
fn deletes_a_period_a_target_or_everything() {
    let at = |s: i64| Some(START + s * 1000);
    let mut t = T::new();
    t.on(app("mail", "Inbox"), 100);
    t.on(app("notes", "List"), 100);
    // The middle of one stretch: both ends stay.
    let period = |from, to, target| Deletion {
        from_ms: at(from),
        to_ms: at(to),
        target,
        ..Deletion::default()
    };
    t.engine.delete_timeline(&period(20, 50, None)).unwrap();
    assert_eq!(
        t.seen(),
        [
            row("mail", "Inbox", 0, 20),
            row("mail", "Inbox", 50, 100),
            row("notes", "List", 100, 200),
        ]
    );
    // Over the border between two, of one target only.
    let notes = Some(Target::app("notes"));
    t.engine.delete_timeline(&period(90, 120, notes)).unwrap();
    assert_eq!(
        t.seen()[1..],
        [
            row("mail", "Inbox", 50, 100),
            row("notes", "List", 120, 200),
        ]
    );
    let mail = Deletion {
        target: Some(Target::app("mail")),
        ..Deletion::default()
    };
    assert_eq!(t.engine.delete_timeline(&mail).unwrap(), 2);
    assert_eq!(t.texts(), 1);
    // Recording goes on, as a new stretch.
    t.on(app("notes", "List"), 30);
    assert_eq!(t.engine.delete_timeline(&Deletion::default()).unwrap(), 2);
    t.on(app("notes", "List"), 30);
    assert_eq!(t.seen(), [row("notes", "List", 230, 260)]);
    // Screen time goes down with it, and the log says no titles.
    let st = t.engine.screen_time(DAY, DAY, Whose::All).unwrap();
    assert_eq!(st.total_secs, 30);
    let log = format!("{:?}", t.engine.audit_log(50).unwrap());
    assert!(log.contains("timeline_deleted") && !log.contains("Inbox"));
}

#[test]
fn deleted_titles_are_gone_from_the_file() {
    let dir = std::env::temp_dir().join(format!("clockblock-test-{}", LineageId::random().0));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("core.sqlite");
    let clock = Arc::new(FakeClock::new(UnixMillis(START)));
    let mut t = T {
        engine: open(Store::open(&path).unwrap(), &clock),
        clock,
    };
    t.on(app("mail", "Dismissal letter"), 60);
    t.engine.flush().unwrap();
    let holds = || {
        std::fs::read_dir(&dir).unwrap().any(|f| {
            let bytes = std::fs::read(f.unwrap().path()).unwrap();
            bytes.windows(16).any(|w| w == b"Dismissal letter")
        })
    };
    assert!(holds());
    t.engine.delete_timeline(&Deletion::default()).unwrap();
    assert!(!holds());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn titles_stay_out_of_everything_else() {
    let mut t = T::new();
    t.on(page("https://example.org/private-path", "Secret title"), 60);
    let e = &mut t.engine;
    let mut said = format!("{:?}{:?}", e.status(), e.desired_state());
    said += &format!(
        "{:?}{:?}",
        e.screen_time(DAY, DAY, Whose::All),
        e.audit_log(100)
    );
    said += &e.export_bundle();
    assert!(said.contains("example.org"));
    assert!(!said.contains("Secret title") && !said.contains("private-path"));
}
