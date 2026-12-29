use std::cell::RefCell;
use std::collections::HashMap;

use super::*;
use crate::category::{Category, Matcher};
use crate::localtime::Weekday;

// 2026-12-14 (Monday).
const MON: i32 = 20_801;

fn at(day: i32, hm: &str) -> LocalDateTime {
    LocalDateTime::new(day, hm.parse::<TimeOfDay>().unwrap().secs())
}

fn range(s: &str, e: &str) -> TimeRange {
    TimeRange {
        days: vec![],
        start: s.parse().unwrap(),
        end: e.parse().unwrap(),
    }
}

fn rule(id: &str, spec: RuleSpec) -> Rule {
    Rule {
        lineage: LineageId::random(),
        def: RuleDef {
            id: id.into(),
            name: String::new(),
            enabled: true,
            spec,
        },
        may_override: None,
    }
}

fn social() -> Category {
    Category {
        id: CategoryId::new("social"),
        name: "Social".into(),
        matchers: vec![
            Matcher::Domain {
                pattern: "bsky.app".into(),
            },
            Matcher::AppId {
                pattern: "com.tinyspeck.slackmacgap".into(),
            },
        ],
        ..Category::default()
    }
}

fn budget(limit_min: u64, levels: Escalation) -> RuleSpec {
    RuleSpec::Budget(BudgetSpec {
        targets: vec![TargetRef::Category(CategoryId::new("social"))],
        limit: Measure::Time(Duration::from_secs(limit_min * 60)),
        window: Window::Day,
        combined: true,
        levels,
        overuse: Overuse::Debt,
        day_start: None,
    })
}

/// Test harness: usage per (lineage, window day) and a fixed "now".
struct World {
    rs: Ruleset,
    now: LocalDateTime,
    usage: RefCell<HashMap<(LineageId, i32), Duration>>,
    exempt: Vec<Target>,
}

impl World {
    fn new(rules: Vec<Rule>) -> Self {
        World {
            rs: Ruleset {
                categories: [(CategoryId::new("social"), social())].into(),
                rules,
            },
            now: at(MON, "12:00"),
            usage: RefCell::new(HashMap::new()),
            exempt: vec![],
        }
    }

    fn use_for(&self, rule: usize, minutes: u64) {
        self.used_before(0, rule, minutes);
    }

    /// Used so many days ago.
    fn used_before(&self, days: i32, rule: usize, minutes: u64) {
        let lineage = self.rs.rules[rule].lineage;
        let day = Window::Day.start(&self.now, TimeOfDay::from_hm(4, 0)) - days;
        self.usage
            .borrow_mut()
            .insert((lineage, day), Duration::from_secs(minutes * 60));
    }

    fn eval(&self, t: &Target) -> Evaluation {
        let usage = |l: LineageId, d: i32| {
            self.usage
                .borrow()
                .get(&(l, d))
                .copied()
                .unwrap_or_default()
        };
        let exempt = |t: &Target| self.exempt.contains(t);
        let ctx = EvalContext {
            now: self.now,
            day_start: TimeOfDay::from_hm(4, 0),
            usage: &usage,
            focus_exempt: &exempt,
        };
        self.rs.evaluate(t, &ctx)
    }

    fn level(&self, t: &Target) -> Level {
        self.eval(t).decision.level
    }
}

fn delay(s: u64) -> Level {
    Level::Friction(FrictionKind::Delay {
        delay: Duration::from_secs(s),
    })
}

#[test]
fn default_escalation_warns_then_frictions_then_blocks() {
    let e = Escalation::default();
    let hour = Measure::Time(Duration::from_secs(3600));
    let m = |n: u64| Duration::from_secs(n * 60);
    assert_eq!(e.level(m(47), hour), Level::Allow);
    assert_eq!(e.level(m(48), hour), Level::Warn);
    assert_eq!(e.level(m(60), hour), delay(60));
    assert_eq!(e.level(m(61), hour), Level::Block);
    assert_eq!(e.block_at(hour), Some(m(61)));
    let gentle = Escalation::Preset(EscalationPreset::Gentle);
    assert_eq!(gentle.level(m(500), hour), Level::Warn);
    assert_eq!(gentle.block_at(hour), None);
}

#[test]
fn budgets_apply_to_category_members_only() {
    let w = World::new(vec![rule(
        "social-daily",
        budget(60, Escalation::default()),
    )]);
    let bsky = Target::domain("www.bsky.app");
    let slack = Target::app("com.tinyspeck.slackmacgap");
    let other = Target::domain("docs.rs");

    assert_eq!(w.level(&bsky), Level::Allow);
    w.use_for(0, 50);
    assert_eq!(w.level(&bsky), Level::Warn);
    assert_eq!(w.level(&slack), Level::Warn);
    w.use_for(0, 61);
    let e = w.eval(&bsky);
    assert_eq!(e.decision.level, Level::Block);
    assert_eq!(w.level(&other), Level::Allow);

    let because = e.because();
    assert_eq!(because.len(), 1);
    let OutcomeDetail::Budget {
        left,
        resets_in_secs,
        ..
    } = &because[0].detail
    else {
        panic!("expected a budget outcome")
    };
    assert_eq!(*left, Some(Measure::Time(Duration::ZERO)));
    assert_eq!(*resets_in_secs, 16 * 3600); // 12:00 → 04:00
}

#[test]
fn usage_resets_with_the_window() {
    let mut w = World::new(vec![rule(
        "social-daily",
        budget(60, Escalation::default()),
    )]);
    w.use_for(0, 61);
    assert_eq!(w.level(&Target::domain("bsky.app")), Level::Block);
    w.now = at(MON + 1, "04:00");
    assert_eq!(w.level(&Target::domain("bsky.app")), Level::Allow);
}

#[test]
fn schedules_follow_their_time_ranges() {
    let spec = RuleSpec::Schedule(ScheduleSpec {
        targets: vec![TargetRef::Domain("youtube.com".into())],
        when: vec![TimeRange {
            days: vec![Weekday::Mon],
            start: "09:00".parse().unwrap(),
            end: "17:00".parse().unwrap(),
        }],
        level: Level::Block,
    });
    let mut w = World::new(vec![rule("work", spec)]);
    let yt = Target::domain("m.youtube.com");
    assert_eq!(w.level(&yt), Level::Block);
    w.now = at(MON, "17:00");
    assert_eq!(w.level(&yt), Level::Allow);
    w.now = at(MON + 1, "10:00"); // Tuesday
    assert_eq!(w.level(&yt), Level::Allow);
}

#[test]
fn focus_blocks_everything_but_the_allowlist_and_exempt_apps() {
    let spec = RuleSpec::Focus(FocusSpec {
        allow_only: vec![
            TargetRef::Domain("docs.rs".into()),
            TargetRef::App("com.microsoft.VSCode".into()),
        ],
        when: vec![range("09:00", "13:00")],
        level: Level::Block,
    });
    let mut w = World::new(vec![rule("deep-work", spec)]);
    w.exempt = vec![Target::app("app.zen-browser.zen")];
    assert_eq!(w.level(&Target::domain("docs.rs")), Level::Allow);
    assert_eq!(w.level(&Target::app("com.microsoft.vscode")), Level::Allow);
    assert_eq!(w.level(&Target::app("app.zen-browser.zen")), Level::Allow);
    assert_eq!(w.level(&Target::domain("bsky.app")), Level::Block);
    assert_eq!(
        w.level(&Target::app("com.valvesoftware.steam")),
        Level::Block
    );

    let usage = |_: LineageId, _: i32| Duration::ZERO;
    let none = |_: &Target| false;
    let mut ctx = EvalContext {
        now: w.now,
        day_start: TimeOfDay::MIDNIGHT,
        usage: &usage,
        focus_exempt: &none,
    };
    assert_eq!(w.rs.default_level(&ctx), Level::Block);
    ctx.now = at(MON, "13:00");
    assert_eq!(w.rs.default_level(&ctx), Level::Allow);
}

#[test]
fn exceptions_relax_only_rules_they_may_override() {
    let schedule = RuleSpec::Schedule(ScheduleSpec {
        targets: vec![TargetRef::Category(CategoryId::new("social"))],
        when: vec![range("00:00", "00:00")],
        level: Level::Block,
    });
    let exception = |overrides| {
        RuleSpec::Exception(ExceptionSpec {
            targets: vec![TargetRef::Domain("bsky.app".into())],
            when: vec![],
            priority: 0,
            overrides,
            level: ExceptionLevel::Warn,
        })
    };
    let bsky = Target::domain("bsky.app");

    // Overrides budgets only: the schedule still blocks.
    let w = World::new(vec![
        rule("budget", budget(60, Escalation::default())),
        rule("always", schedule.clone()),
        rule(
            "bsky-ok",
            exception(vec![OverrideRef::Kind(RuleKind::Budget)]),
        ),
    ]);
    w.use_for(0, 120);
    let e = w.eval(&bsky);
    assert_eq!(e.decision.level, Level::Block);
    assert_eq!(e.decision.because, vec![w.rs.rules[1].lineage]);

    // Overrides everything: both rules relaxed to Warn.
    let w = World::new(vec![
        rule("budget", budget(60, Escalation::default())),
        rule("always", schedule.clone()),
        rule("bsky-ok", exception(vec![])),
    ]);
    w.use_for(0, 120);
    let e = w.eval(&bsky);
    assert_eq!(e.decision.level, Level::Warn);
    assert_eq!(e.decision.exceptions, vec![w.rs.rules[2].lineage]);
    // Slack is in the category but not in the exception.
    assert_eq!(
        w.level(&Target::app("com.tinyspeck.slackmacgap")),
        Level::Block
    );

    // Named rule, and the server's may_override narrows further.
    let mut w = World::new(vec![
        rule("always", schedule),
        rule(
            "bsky-ok",
            exception(vec![OverrideRef::Rule {
                rule: "always".into(),
            }]),
        ),
    ]);
    assert_eq!(w.level(&bsky), Level::Warn);
    w.rs.rules[1].may_override = Some(BTreeSet::new());
    assert_eq!(w.level(&bsky), Level::Block);
}

#[test]
fn disabled_rules_do_nothing() {
    let mut w = World::new(vec![rule(
        "social-daily",
        budget(0, Escalation::Preset(EscalationPreset::Strict)),
    )]);
    assert_eq!(w.level(&Target::domain("bsky.app")), Level::Block);
    w.rs.rules[0].def.enabled = false;
    assert_eq!(w.level(&Target::domain("bsky.app")), Level::Allow);
    assert!(w.rs.named_targets().is_empty());
}

#[test]
fn counting_and_named_targets() {
    let w = World::new(vec![
        rule("social-daily", budget(60, Escalation::default())),
        rule(
            "yt",
            RuleSpec::Schedule(ScheduleSpec {
                targets: vec![TargetRef::Domain("YouTube.com".into())],
                when: vec![range("22:00", "07:00")],
                level: Level::Block,
            }),
        ),
    ]);
    let active = [
        Target::app("app.zen-browser.zen"),
        Target::domain("bsky.app"),
    ];
    let counting: Vec<&str> =
        w.rs.counting_rules(&active)
            .map(|r| r.def.id.as_str())
            .collect();
    assert_eq!(counting, ["social-daily"]);
    assert_eq!(w.rs.counting_rules(&[Target::domain("docs.rs")]).count(), 0);
    let named = w.rs.named_targets();
    assert!(named.contains(&Target::domain("bsky.app")));
    assert!(named.contains(&Target::domain("youtube.com")));
    assert!(named.contains(&Target::app("com.tinyspeck.slackmacgap")));
    assert_eq!(named.len(), 3);
}

#[test]
fn evaluation_does_not_depend_on_rule_order() {
    let schedule = RuleSpec::Schedule(ScheduleSpec {
        targets: vec![TargetRef::Domain("bsky.app".into())],
        when: vec![range("00:00", "00:00")],
        level: delay(30),
    });
    let exc = |p, l| {
        RuleSpec::Exception(ExceptionSpec {
            targets: vec![TargetRef::Category(CategoryId::new("social"))],
            when: vec![],
            priority: p,
            overrides: vec![],
            level: l,
        })
    };
    let rules = vec![
        rule("a", budget(60, Escalation::default())),
        rule("b", schedule),
        rule("c", exc(1, ExceptionLevel::Allow)),
        rule("d", exc(1, ExceptionLevel::Warn)),
        rule("e", exc(0, ExceptionLevel::Allow)),
    ];
    let reference = {
        let w = World::new(rules.clone());
        w.use_for(0, 61);
        w.eval(&Target::domain("bsky.app")).decision
    };
    assert_eq!(reference.level, Level::Warn);
    // Every rotation and the reverse order.
    for k in 0..rules.len() {
        for rev in [false, true] {
            let mut r = rules.clone();
            r.rotate_left(k);
            if rev {
                r.reverse();
            }
            let w = World::new(r);
            let budget_idx = w.rs.rules.iter().position(|x| x.def.id == "a").unwrap();
            w.use_for(budget_idx, 61);
            assert_eq!(w.eval(&Target::domain("bsky.app")).decision, reference);
        }
    }
}

fn earning(budget: &str, target: &str, every: u64, gives: u64, at_most: u64) -> RuleSpec {
    let m = |n: u64| Duration::from_secs(n * 60);
    RuleSpec::Earning(EarningSpec {
        budget: budget.into(),
        targets: vec![TargetRef::App(target.into())],
        results: None,
        every: Amount::Time(m(every)),
        gives: m(gives),
        at_most: m(at_most),
        keep: None,
    })
}

/// `(limit, earned, left)` of the first rule, in minutes.
fn budget_now(w: &World) -> (u64, u64, u64) {
    let e = w.eval(&Target::domain("bsky.app"));
    let OutcomeDetail::Budget {
        limit,
        earned,
        left,
        ..
    } = e.outcomes[0].detail
    else {
        panic!("not a budget")
    };
    let m = |d: Duration| d.as_secs() / 60;
    (
        m(limit.time().unwrap()),
        m(earned),
        m(left.unwrap().time().unwrap()),
    )
}

#[test]
fn useful_time_raises_the_limit_of_its_budget() {
    let strict = Escalation::Preset(EscalationPreset::Strict);
    let mut w = World::new(vec![
        rule("social", budget(30, strict.clone())),
        rule("anki", earning("social", "net.ankiweb.dtop", 10, 5, 20)),
        rule("maths", earning("social", "org.maths", 1, 1, 60)),
        rule("elsewhere", earning("other", "org.maths", 1, 1, 60)),
    ]);
    let bsky = Target::domain("bsky.app");
    w.use_for(0, 30);
    assert_eq!(w.level(&bsky), Level::Block);
    // Not yet 10 minutes: nothing.
    w.use_for(1, 9);
    assert_eq!(budget_now(&w), (30, 0, 0));
    w.use_for(1, 29);
    assert_eq!(budget_now(&w), (40, 10, 10));
    // Warns at 80 % of what the limit is now.
    assert_eq!(w.level(&bsky), Level::Allow);
    w.use_for(0, 32);
    assert_eq!(w.level(&bsky), Level::Warn);
    // Never more than the most it may give; several add up.
    w.use_for(1, 500);
    assert_eq!(budget_now(&w), (50, 20, 18));
    w.use_for(2, 3);
    assert_eq!(budget_now(&w), (53, 23, 21));
    // For another budget, which doesn't exist.
    w.use_for(3, 60);
    assert_eq!(budget_now(&w), (53, 23, 21));
    // Useful apps are not limited by it.
    let e = w.eval(&Target::app("net.ankiweb.dtop"));
    assert_eq!((e.outcomes.len(), e.decision.level), (0, Level::Allow));
    w.rs.rules[1].def.enabled = false;
    assert_eq!(budget_now(&w), (33, 3, 1));
}

/// [`earning`], and what is left over stays, up to `keep` minutes.
fn keeping(target: &str, every: u64, gives: u64, at_most: u64, keep: u64) -> RuleSpec {
    match earning("social", target, every, gives, at_most) {
        RuleSpec::Earning(e) => RuleSpec::Earning(EarningSpec {
            keep: Some(Duration::from_secs(keep * 60)),
            ..e
        }),
        _ => unreachable!(),
    }
}

/// `(earned, kept, later)` of the earning rule `i` for the first rule, in minutes.
fn kept_now(w: &World, i: usize) -> (u64, u64, u64) {
    let usage = |l: LineageId, d: i32| w.usage.borrow().get(&(l, d)).copied().unwrap_or_default();
    let ctx = EvalContext {
        now: w.now,
        day_start: TimeOfDay::from_hm(4, 0),
        usage: &usage,
        focus_exempt: &|_| false,
    };
    let e = &w.rs.earnings(&w.rs.rules[0], &ctx)[i];
    let m = |d: Duration| d.as_secs() / 60;
    (m(e.earned), m(e.kept), m(e.later))
}

#[test]
fn time_left_over_is_kept_up_to_a_limit() {
    let strict = Escalation::Preset(EscalationPreset::Strict);
    let mut w = World::new(vec![
        rule("social", budget(30, strict)),
        rule("anki", keeping("net.ankiweb.dtop", 1, 1, 40, 60)),
        rule("maths", earning("social", "org.maths", 1, 1, 60)),
    ]);
    // Three days ago: 40 earned, 10 of them used.
    w.used_before(3, 1, 40);
    w.used_before(3, 0, 40);
    assert_eq!(kept_now(&w, 0), (0, 30, 30));
    assert_eq!(budget_now(&w), (60, 30, 60));
    // What ends with the day is used before what stays.
    w.used_before(3, 2, 4);
    assert_eq!(kept_now(&w, 0), (0, 34, 34));
    assert_eq!(kept_now(&w, 1), (0, 0, 0), "without `keep`, it ends");
    // The next day adds 40: no more than 60 stay.
    w.used_before(2, 1, 40);
    assert_eq!(kept_now(&w, 0), (0, 60, 60));
    // Today's come on top for today, and only the most stays for tomorrow.
    w.use_for(1, 20);
    assert_eq!(kept_now(&w, 0), (20, 60, 60));
    assert_eq!(budget_now(&w), (110, 80, 110));
    // The budget's own time is used first.
    w.use_for(0, 30);
    assert_eq!(kept_now(&w, 0), (20, 60, 60));
    w.use_for(0, 55);
    assert_eq!(kept_now(&w, 0), (20, 60, 55));
    // Used up yesterday, nothing is left.
    w.used_before(1, 0, 200);
    assert_eq!(kept_now(&w, 0), (20, 0, 0));

    // Two weeks later nobody remembers.
    w.usage.borrow_mut().clear();
    w.used_before(13, 1, 40);
    assert_eq!(kept_now(&w, 0), (0, 40, 40));
    w.now.day += 1;
    assert_eq!(kept_now(&w, 0), (0, 0, 0));
}

#[test]
fn a_week_keeps_from_the_week_before_and_an_hour_nothing() {
    let mut spec = budget(60, Escalation::default());
    let mut window = |w: Window| {
        if let RuleSpec::Budget(b) = &mut spec {
            b.window = w;
        }
        World::new(vec![
            rule("social", spec.clone()),
            rule("anki", keeping("net.ankiweb.dtop", 1, 1, 40, 60)),
        ])
    };
    let mut w = window(Window::Week);
    w.used_before(7, 1, 40);
    w.used_before(14, 1, 40);
    assert_eq!(kept_now(&w, 0), (0, 40, 40));
    w.now.day += 6;
    assert_eq!(kept_now(&w, 0), (0, 40, 40), "until Sunday");
    let w = window(Window::Hour);
    w.used_before(1, 1, 40);
    assert_eq!(kept_now(&w, 0), (0, 0, 0));
}

proptest::proptest! {
    /// Whatever was counted, a change judged tighter never gives more time.
    #[test]
    fn a_tighter_earning_rule_never_gives_more(
        n in (1u64..4, 1u64..4, 1u64..40, 0u64..60),
        o in (1u64..4, 1u64..4, 1u64..40, 0u64..60),
        days in proptest::collection::vec((0u64..60, 0u64..40, 0u64..40), 14),
    ) {
        let limit = |(every, gives, at_most, keep): (u64, u64, u64, u64)| {
            let spec = match keep {
                0 => earning("social", "net.ankiweb.dtop", every, gives, at_most),
                k => keeping("net.ankiweb.dtop", every, gives, at_most, k),
            };
            let w = World::new(vec![
                rule("social", budget(20, Escalation::default())),
                rule("anki", spec),
                rule("maths", keeping("org.maths", 1, 1, 15, 30)),
            ]);
            for (i, (used, anki, maths)) in days.iter().enumerate() {
                w.used_before(i as i32, 0, *used);
                w.used_before(i as i32, 1, *anki);
                w.used_before(i as i32, 2, *maths);
            }
            for i in 0..2 {
                let (_, kept, later) = kept_now(&w, i);
                let most = if i == 0 { keep } else { 30 };
                assert!(kept <= most && later <= most);
            }
            (budget_now(&w).0, w.rs.rules[1].def.clone())
        };
        let ((n, new), (o, old)) = (limit(n), limit(o));
        if crate::change::rule_change(Some(&old), Some(&new)) != crate::change::Direction::Loosen {
            proptest::prop_assert!(n <= o);
        }
    }
}

#[test]
fn earning_counts_in_the_window_of_its_budget() {
    let mut weekly = budget(60, Escalation::default());
    if let RuleSpec::Budget(b) = &mut weekly {
        b.window = Window::Week;
    }
    let w = World::new(vec![
        rule("social", weekly),
        rule("anki", earning("social", "net.ankiweb.dtop", 10, 5, 20)),
        rule("lost", earning("gone", "net.ankiweb.dtop", 10, 5, 20)),
    ]);
    let none = |_: LineageId, _: i32| Duration::ZERO;
    let ctx = EvalContext {
        now: at(MON + 2, "12:00"),
        day_start: TimeOfDay::from_hm(4, 0),
        usage: &none,
        focus_exempt: &|_| false,
    };
    let window = |i: usize| w.rs.count_window(&w.rs.rules[i], &ctx);
    assert_eq!(
        (window(0), window(1), window(2)),
        (Some(MON), Some(MON), None)
    );
    let anki = [Target::app("net.ankiweb.dtop")];
    let counting: Vec<_> = w.rs.counting_rules(&anki).map(|r| &r.def.id).collect();
    assert_eq!(counting, ["anki", "lost"]);
}

#[test]
fn earning_rules_are_checked_and_kept_as_written() {
    let read = |spec: &str| -> Result<RuleDef, _> {
        serde_json::from_str(&format!(
            r#"{{"id":"anki","type":"earning","spec":{{"budget":"social",{spec}}}}}"#
        ))
    };
    let app = r#""targets":[{"app":"net.ankiweb.dtop"}]"#;
    let cards = r#""results":{"source":"anki","unit":"cards"}"#;
    for ok in [
        format!(r#"{app},"every":"10m","gives":"5m","at_most":"30m""#),
        format!(r#"{cards},"every":20,"gives":"5m","at_most":"30m""#),
    ] {
        let r = read(&ok).unwrap();
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["spec"]["every"].is_number(), ok.contains("cards"));
        assert_eq!(r, serde_json::from_value(v).unwrap());
    }
    for bad in [
        format!(r#"{app},"every":"0s","gives":"5m","at_most":"30m""#),
        format!(r#"{app},"every":"10m","gives":"30s","at_most":"30m""#),
        format!(r#"{app},"every":"10m","gives":"5m","at_most":"8d""#),
        format!(r#"{app},"every":"10m","gives":"5m""#),
        r#""every":"10m","gives":"5m","at_most":"30m""#.to_owned(),
        format!(r#"{app},"every":600,"gives":"5m","at_most":"30m""#),
        format!(r#"{cards},"every":"10m","gives":"5m","at_most":"30m""#),
        format!(r#"{cards},"every":0,"gives":"5m","at_most":"30m""#),
        format!(r#"{cards},{app},"every":20,"gives":"5m","at_most":"30m""#),
        r#""results":{"source":"","unit":"cards"},"every":20,"gives":"5m","at_most":"30m""#.into(),
    ] {
        assert!(read(&bad).is_err(), "{bad}");
    }
}

fn videos(n: u32, window: Window, levels: Escalation) -> RuleSpec {
    RuleSpec::Budget(BudgetSpec {
        limit: Measure::Videos(n),
        window,
        levels,
        ..match budget(60, Escalation::default()) {
            RuleSpec::Budget(b) => b,
            _ => unreachable!(),
        }
    })
}

#[test]
fn a_limit_is_time_or_videos() {
    let read = |t: &str| serde_json::from_str::<Measure>(t);
    for (text, m) in [
        (r#""30m""#, Measure::Time(Duration::from_secs(1800))),
        (r#""1 video""#, Measure::Videos(1)),
        (r#""12 videos""#, Measure::Videos(12)),
    ] {
        assert_eq!(read(text).unwrap(), m);
        assert_eq!(serde_json::to_string(&m).unwrap(), text);
    }
    assert_eq!(read("1800").unwrap(), read(r#""30m""#).unwrap());
    assert_eq!(read(r#""3videos""#).unwrap(), Measure::Videos(3));
    for bad in [
        r#""videos""#,
        r#""-1 videos""#,
        r#""a few videos""#,
        "-5",
        "[]",
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
    let check = |spec: RuleSpec| rule("r", spec).def.validate();
    let day = Window::Day;
    assert!(check(videos(10, day, Escalation::default())).is_ok());
    assert!(check(videos(1, Window::Visit, Escalation::default())).is_ok());
    assert!(check(videos(0, day, Escalation::default())).is_err());
    let plus = Escalation::Steps(vec![step(100, 60, Level::Block)]);
    assert!(check(videos(10, day, plus)).is_err());
    let RuleSpec::Budget(b) = budget(60, Escalation::default()) else {
        unreachable!()
    };
    let window = Window::Visit;
    assert!(check(RuleSpec::Budget(BudgetSpec { window, ..b })).is_err());
}

/// The last one allowed is watched to its end; the next is what is blocked.
#[test]
fn the_video_after_the_last_is_blocked() {
    use Level::{Allow, Block, Warn};
    let at = |p: EscalationPreset, n: u32, used: u64| {
        Escalation::Preset(p).level(Duration::from_millis(used), Measure::Videos(n))
    };
    let run = |p, n, to| (0..=to).map(|u| at(p, n, u)).collect::<Vec<_>>();
    use EscalationPreset::{Default, Gentle, Strict};
    assert_eq!(
        run(Default, 5, 6),
        [Allow, Allow, Allow, Allow, Allow, Warn, Block]
    );
    assert_eq!(run(Strict, 5, 6), run(Default, 5, 6));
    assert_eq!(at(Gentle, 5, 100), Warn);
    assert_eq!(run(Default, 1, 2), [Allow, Allow, Block]);
}

/// Minutes counted by a rule must not turn into as many videos or cards.
#[test]
fn each_unit_has_its_own_counter() {
    let time = rule("r", budget(60, Escalation::default()));
    assert_eq!(time.counter(), time.lineage);
    let as_videos = videos(10, Window::Day, Escalation::default()).counter(time.lineage);
    let results = |source: &str, unit: &str| {
        let RuleSpec::Earning(e) = earning("social", "net.ankiweb.dtop", 10, 5, 30) else {
            unreachable!()
        };
        RuleSpec::Earning(EarningSpec {
            targets: Vec::new(),
            results: Some(ResultsRef {
                source: source.into(),
                unit: unit.into(),
            }),
            every: Amount::Results(20),
            ..e
        })
        .counter(time.lineage)
    };
    let cards = results("anki", "cards");
    assert_eq!(cards, results("anki", " Cards"));
    let all = BTreeSet::from([time.lineage, as_videos, cards, results("anki", "decks")]);
    assert_eq!(all.len(), 4);
}
