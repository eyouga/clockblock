//! Direction of a change and change policies
//! ([rules.md §6.2–§6.3](../../docs/rules.md#62-direction)).
//!
//! Direction is computed **structurally** from the old and new definitions.
//! Anything that is not provably tighter (or without effect) is a loosen.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::category::Category;
use crate::duration_text;
use crate::level::Level;
use crate::localtime::covers;
use crate::rules::{
    BudgetSpec, EarningSpec, Escalation, Measure, RuleDef, RuleKind, RuleSpec, TargetRef,
};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// No effect on enforcement (rename…).
    Neutral,
    Tighten,
    Loosen,
}

impl Direction {
    /// Combined direction of several parts of one change: any loosen makes
    /// it a loosen.
    pub fn and(self, other: Direction) -> Direction {
        self.max(other)
    }
}

/// How changes of one direction are applied in a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Immediate,
    Delayed(#[serde(with = "duration_text::as_text")] Duration),
}

/// Upper bound for any delay (`policy_delay_max`).
pub const POLICY_DELAY_MAX: Duration = Duration::from_secs(7 * 24 * 3600);

impl Policy {
    pub fn delay(self) -> Duration {
        match self {
            Policy::Immediate => Duration::ZERO,
            Policy::Delayed(d) => d.min(POLICY_DELAY_MAX),
        }
    }
}

fn level_at_least(new: &Level, old: &Level) -> bool {
    new.at_least(old)
}

fn superset<T: Ord + Clone>(new: &[T], old: &[T]) -> bool {
    let n: BTreeSet<&T> = new.iter().collect();
    old.iter().all(|t| n.contains(t))
}

/// Whether `new`'s escalation is at least as strict as `old`'s for every
/// usage. Levels are non-decreasing step functions of usage, so checking
/// at zero and at each of `old`'s thresholds is exact.
fn escalation_at_least(
    new: &Escalation,
    new_limit: Measure,
    old: &Escalation,
    old_limit: Measure,
) -> bool {
    std::iter::once(Duration::ZERO)
        .chain(
            old.steps()
                .iter()
                .map(|s| Escalation::threshold(s, old_limit)),
        )
        .all(|u| level_at_least(&new.level(u, new_limit), &old.level(u, old_limit)))
}

fn budget_at_least(n: &BudgetSpec, o: &BudgetSpec) -> bool {
    superset(&n.targets, &o.targets)
        && n.limit.within(o.limit)
        && n.window == o.window
        && n.day_start == o.day_start
        && (n.combined || !o.combined)
        && (n.overuse == o.overuse || n.overuse == crate::rules::Overuse::Debt)
        && escalation_at_least(&n.levels, n.limit, &o.levels, o.limit)
}

/// Whether `n` never earns more than `o`. Both earn in steps, so checking at
/// each of `n`'s is exact.
fn earning_at_least(n: &EarningSpec, o: &EarningSpec) -> bool {
    let steps = n.at_most.as_millis().div_ceil(n.gives.as_millis().max(1));
    n.budget == o.budget
        && n.results == o.results
        && n.keep.unwrap_or_default() <= o.keep.unwrap_or_default()
        && superset(&o.targets, &n.targets)
        && (1..=u64::try_from(steps).unwrap_or(u64::MAX)).all(|k| {
            let counted = Duration::from_millis(n.every.counted().saturating_mul(k));
            n.earned(counted) <= o.earned(counted)
        })
}

/// Whether `new` restricts at least as much as `old` (same kind).
fn spec_at_least(new: &RuleSpec, old: &RuleSpec) -> bool {
    match (new, old) {
        (RuleSpec::Budget(n), RuleSpec::Budget(o)) => budget_at_least(n, o),
        (RuleSpec::Schedule(n), RuleSpec::Schedule(o)) => {
            superset(&n.targets, &o.targets)
                && covers(&n.when, &o.when)
                && level_at_least(&n.level, &o.level)
        }
        (RuleSpec::Focus(n), RuleSpec::Focus(o)) => {
            superset(&o.allow_only, &n.allow_only)
                && covers(&n.when, &o.when)
                && level_at_least(&n.level, &o.level)
        }
        (RuleSpec::Exception(n), RuleSpec::Exception(o)) => {
            let when_ok = o.when.is_empty() || (!n.when.is_empty() && covers(&o.when, &n.when));
            let overrides_ok = o.overrides.is_empty()
                || (!n.overrides.is_empty() && superset(&o.overrides, &n.overrides));
            superset(&o.targets, &n.targets)
                && when_ok
                && n.priority == o.priority
                && overrides_ok
                && level_at_least(&n.level.level(), &o.level.level())
        }
        (RuleSpec::Earning(n), RuleSpec::Earning(o)) => earning_at_least(n, o),
        _ => false,
    }
}

/// Rules that allow more, rather than less.
fn relaxes(kind: RuleKind) -> bool {
    matches!(kind, RuleKind::Exception | RuleKind::Earning)
}

fn add(spec: Option<&RuleSpec>) -> Direction {
    match spec {
        None => Direction::Neutral,
        Some(s) if relaxes(s.kind()) => Direction::Loosen,
        Some(_) => Direction::Tighten,
    }
}

fn remove(spec: Option<&RuleSpec>) -> Direction {
    match spec {
        None => Direction::Neutral,
        Some(s) if relaxes(s.kind()) => Direction::Tighten,
        Some(_) => Direction::Loosen,
    }
}

/// Direction of replacing rule `old` by `new` (`None` = absent).
pub fn rule_change(old: Option<&RuleDef>, new: Option<&RuleDef>) -> Direction {
    let active = |d: Option<&RuleDef>| d.filter(|d| d.enabled).map(|d| d.spec.clone());
    let (o, n) = (active(old), active(new));
    match (&o, &n) {
        (None, None) => Direction::Neutral,
        (None, Some(_)) => add(n.as_ref()),
        (Some(_), None) => remove(o.as_ref()),
        (Some(os), Some(ns)) if os == ns => Direction::Neutral,
        (Some(os), Some(ns)) if os.kind() == ns.kind() => {
            if spec_at_least(ns, os) {
                Direction::Tighten
            } else {
                Direction::Loosen
            }
        }
        (Some(_), Some(_)) => remove(o.as_ref()).and(add(n.as_ref())),
    }
}

/// How the rules use a category: as something to restrict (budget and
/// schedule targets) or to relax (exception targets, focus allowlists, what
/// earns time).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CategoryUse {
    pub restricts: bool,
    pub relaxes: bool,
}

impl CategoryUse {
    /// How `rules` (enabled ones) use category `id`.
    pub fn of<'a>(
        id: &crate::category::CategoryId,
        rules: impl IntoIterator<Item = &'a RuleDef>,
    ) -> Self {
        let mut u = CategoryUse::default();
        for r in rules.into_iter().filter(|r| r.enabled) {
            let named = r
                .spec
                .target_refs()
                .iter()
                .any(|t| matches!(t, TargetRef::Category(c) if c == id));
            if named {
                match r.spec.kind() {
                    RuleKind::Budget | RuleKind::Schedule => u.restricts = true,
                    RuleKind::Focus | RuleKind::Exception | RuleKind::Earning => u.relaxes = true,
                }
            }
        }
        u
    }
}

impl CategoryUse {
    /// Uses of either.
    pub fn or(self, other: CategoryUse) -> CategoryUse {
        CategoryUse {
            restricts: self.restricts || other.restricts,
            relaxes: self.relaxes || other.relaxes,
        }
    }
}

/// Direction of replacing a category's definition
/// ([ADR 0035](../../docs/adr/0035-category-includes-templates-site-sections.md)).
/// What it matches **grows** with added matchers or includes and removed
/// excludes, and **shrinks** with the reverse. Growing tightens what
/// restricts and loosens what relaxes; shrinking does the opposite. `used`
/// must cover the category and every category that includes it.
pub fn category_change(
    old: Option<&Category>,
    new: Option<&Category>,
    used: CategoryUse,
) -> Direction {
    fn set<T: Ord + Clone>(c: Option<&Category>, f: impl Fn(&Category) -> &[T]) -> BTreeSet<T> {
        c.map(|c| f(c).iter().cloned().collect())
            .unwrap_or_default()
    }
    fn differ<T: Ord>(a: &BTreeSet<T>, b: &BTreeSet<T>) -> bool {
        a.difference(b).next().is_some()
    }
    // A category that does not exist matches nothing: creating one can only
    // grow, deleting one can only shrink, whatever its excludes.
    let some = |c: &Category| !c.matchers.is_empty() || !c.includes.is_empty();
    let (grows, shrinks) = match (old, new) {
        (None, None) => (false, false),
        (None, Some(n)) => (some(n), false),
        (Some(o), None) => (false, some(o)),
        (Some(_), Some(_)) => {
            let (om, nm) = (set(old, |c| &c.matchers), set(new, |c| &c.matchers));
            let (oi, ni) = (set(old, |c| &c.includes), set(new, |c| &c.includes));
            let (ox, nx) = (set(old, |c| &c.excludes), set(new, |c| &c.excludes));
            (
                differ(&nm, &om) || differ(&ni, &oi) || differ(&ox, &nx),
                differ(&om, &nm) || differ(&oi, &ni) || differ(&nx, &ox),
            )
        }
    };
    let mut d = Direction::Neutral;
    if grows {
        d = d.and(if used.relaxes {
            Direction::Loosen
        } else {
            Direction::Tighten
        });
    }
    if shrinks {
        d = d.and(if used.restricts {
            Direction::Loosen
        } else {
            Direction::Tighten
        });
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::{CategoryId, Matcher};
    use crate::level::FrictionKind;
    use crate::localtime::{TimeRange, Window};
    use crate::rules::{
        Amount, EscalationPreset, EscalationStep, ExceptionLevel, ExceptionSpec, FocusSpec,
        Overuse, ResultsRef, ScheduleSpec,
    };

    fn budget(limit_min: u64, targets: &[&str], levels: Escalation) -> RuleDef {
        RuleDef {
            id: "b".into(),
            name: String::new(),
            enabled: true,
            spec: RuleSpec::Budget(BudgetSpec {
                targets: targets
                    .iter()
                    .map(|d| TargetRef::Domain((*d).into()))
                    .collect(),
                limit: Measure::Time(Duration::from_secs(limit_min * 60)),
                window: Window::Day,
                combined: true,
                levels,
                overuse: Overuse::Debt,
                day_start: None,
            }),
        }
    }

    fn range(s: &str, e: &str) -> TimeRange {
        TimeRange {
            days: vec![],
            start: s.parse().unwrap(),
            end: e.parse().unwrap(),
        }
    }

    fn schedule(level: Level, when: Vec<TimeRange>) -> RuleDef {
        RuleDef {
            id: "s".into(),
            name: String::new(),
            enabled: true,
            spec: RuleSpec::Schedule(ScheduleSpec {
                targets: vec![TargetRef::Category(CategoryId::new("games"))],
                when,
                level,
            }),
        }
    }

    fn exception(level: ExceptionLevel, overrides: Vec<crate::rules::OverrideRef>) -> RuleDef {
        RuleDef {
            id: "e".into(),
            name: String::new(),
            enabled: true,
            spec: RuleSpec::Exception(ExceptionSpec {
                targets: vec![TargetRef::Domain("docs.rs".into())],
                when: vec![],
                priority: 0,
                overrides,
                level,
            }),
        }
    }

    const DEF: Escalation = Escalation::Preset(EscalationPreset::Default);

    #[test]
    fn adding_and_removing() {
        let b = budget(60, &["youtube.com"], DEF);
        let e = exception(ExceptionLevel::Allow, vec![]);
        assert_eq!(rule_change(None, Some(&b)), Direction::Tighten);
        assert_eq!(rule_change(Some(&b), None), Direction::Loosen);
        assert_eq!(rule_change(None, Some(&e)), Direction::Loosen);
        assert_eq!(rule_change(Some(&e), None), Direction::Tighten);
        let mut off = b.clone();
        off.enabled = false;
        assert_eq!(rule_change(Some(&b), Some(&off)), Direction::Loosen);
        assert_eq!(rule_change(Some(&off), Some(&b)), Direction::Tighten);
        let mut renamed = b.clone();
        renamed.name = "YouTube".into();
        assert_eq!(rule_change(Some(&b), Some(&renamed)), Direction::Neutral);
    }

    #[test]
    fn budgets() {
        let b = budget(60, &["youtube.com"], DEF);
        let lower = budget(30, &["youtube.com"], DEF);
        let more = budget(60, &["youtube.com", "twitch.tv"], DEF);
        let strict = budget(
            60,
            &["youtube.com"],
            Escalation::Preset(EscalationPreset::Strict),
        );
        let gentle = budget(
            60,
            &["youtube.com"],
            Escalation::Preset(EscalationPreset::Gentle),
        );
        assert_eq!(rule_change(Some(&b), Some(&lower)), Direction::Tighten);
        assert_eq!(rule_change(Some(&lower), Some(&b)), Direction::Loosen);
        assert_eq!(rule_change(Some(&b), Some(&more)), Direction::Tighten);
        assert_eq!(rule_change(Some(&more), Some(&b)), Direction::Loosen);
        assert_eq!(rule_change(Some(&b), Some(&strict)), Direction::Tighten);
        assert_eq!(rule_change(Some(&strict), Some(&b)), Direction::Loosen);
        assert_eq!(rule_change(Some(&b), Some(&gentle)), Direction::Loosen);
        // Lower limit but a laxer profile: mixed, so loosen.
        let mixed = budget(
            50,
            &["youtube.com"],
            Escalation::Preset(EscalationPreset::Gentle),
        );
        assert_eq!(rule_change(Some(&b), Some(&mixed)), Direction::Loosen);
        // A custom profile with a longer friction delay is stricter.
        let longer = Escalation::Steps(vec![
            EscalationStep {
                percent: 80,
                plus: Duration::ZERO,
                level: Level::Warn,
            },
            EscalationStep {
                percent: 100,
                plus: Duration::ZERO,
                level: Level::Friction(FrictionKind::Delay {
                    delay: Duration::from_secs(120),
                }),
            },
            EscalationStep {
                percent: 100,
                plus: Duration::from_secs(30),
                level: Level::Block,
            },
        ]);
        let custom = budget(60, &["youtube.com"], longer);
        assert_eq!(rule_change(Some(&b), Some(&custom)), Direction::Tighten);
    }

    #[test]
    fn schedules_and_focus() {
        let s = schedule(Level::Block, vec![range("22:00", "07:00")]);
        let wider = schedule(Level::Block, vec![range("21:00", "08:00")]);
        let warn = schedule(Level::Warn, vec![range("22:00", "07:00")]);
        assert_eq!(rule_change(Some(&s), Some(&wider)), Direction::Tighten);
        assert_eq!(rule_change(Some(&wider), Some(&s)), Direction::Loosen);
        assert_eq!(rule_change(Some(&s), Some(&warn)), Direction::Loosen);

        let focus = |allow: &[&str]| RuleDef {
            id: "f".into(),
            name: String::new(),
            enabled: true,
            spec: RuleSpec::Focus(FocusSpec {
                allow_only: allow
                    .iter()
                    .map(|d| TargetRef::Domain((*d).into()))
                    .collect(),
                when: vec![range("09:00", "12:00")],
                level: Level::Block,
            }),
        };
        let two = focus(&["docs.rs", "github.com"]);
        let one = focus(&["docs.rs"]);
        assert_eq!(rule_change(Some(&two), Some(&one)), Direction::Tighten);
        assert_eq!(rule_change(Some(&one), Some(&two)), Direction::Loosen);
        // Changing type: removing a budget loosens even if a schedule is added.
        assert_eq!(
            rule_change(Some(&budget(60, &["x.com"], DEF)), Some(&s)),
            Direction::Loosen
        );
    }

    #[test]
    fn exceptions() {
        use crate::rules::OverrideRef;
        let all = exception(ExceptionLevel::Allow, vec![]);
        let only_budgets = exception(
            ExceptionLevel::Allow,
            vec![OverrideRef::Kind(RuleKind::Budget)],
        );
        let warn = exception(ExceptionLevel::Warn, vec![]);
        assert_eq!(
            rule_change(Some(&all), Some(&only_budgets)),
            Direction::Tighten
        );
        assert_eq!(
            rule_change(Some(&only_budgets), Some(&all)),
            Direction::Loosen
        );
        assert_eq!(rule_change(Some(&all), Some(&warn)), Direction::Tighten);
        assert_eq!(rule_change(Some(&warn), Some(&all)), Direction::Loosen);
    }

    #[test]
    fn categories_depend_on_use() {
        let id = CategoryId::new("social");
        let cat = |ds: &[&str]| Category {
            id: id.clone(),
            matchers: ds
                .iter()
                .map(|d| Matcher::Domain {
                    pattern: (*d).into(),
                })
                .collect(),
            ..Category::default()
        };
        let (one, two) = (cat(&["x.com"]), cat(&["x.com", "bsky.app"]));
        let restricts = CategoryUse {
            restricts: true,
            relaxes: false,
        };
        let relaxes = CategoryUse {
            restricts: false,
            relaxes: true,
        };
        assert_eq!(
            category_change(Some(&one), Some(&two), restricts),
            Direction::Tighten
        );
        assert_eq!(
            category_change(Some(&two), Some(&one), restricts),
            Direction::Loosen
        );
        assert_eq!(
            category_change(Some(&one), Some(&two), relaxes),
            Direction::Loosen
        );
        assert_eq!(
            category_change(Some(&two), Some(&one), relaxes),
            Direction::Tighten
        );
        assert_eq!(
            category_change(Some(&one), Some(&one), relaxes),
            Direction::Neutral
        );
        assert_eq!(
            category_change(None, Some(&one), CategoryUse::default()),
            Direction::Tighten
        );
        let both = CategoryUse {
            restricts: true,
            relaxes: true,
        };
        assert_eq!(category_change(None, Some(&one), both), Direction::Loosen);

        let rules = [
            budget(60, &["x.com"], DEF),
            RuleDef {
                spec: RuleSpec::Budget(BudgetSpec {
                    targets: vec![TargetRef::Category(id.clone())],
                    ..match budget(60, &[], DEF).spec {
                        RuleSpec::Budget(b) => b,
                        _ => unreachable!(),
                    }
                }),
                ..budget(60, &[], DEF)
            },
        ];
        assert_eq!(CategoryUse::of(&id, &rules), restricts);
        assert_eq!(restricts.or(relaxes), both);
    }

    #[test]
    fn includes_and_excludes_have_directions() {
        let restricts = CategoryUse {
            restricts: true,
            relaxes: false,
        };
        let base = Category {
            id: CategoryId::new("feed"),
            includes: vec![CategoryId::new("instagram")],
            ..Category::default()
        };
        let more = Category {
            includes: vec![CategoryId::new("instagram"), CategoryId::new("x")],
            ..base.clone()
        };
        let excluding = Category {
            excludes: vec![Matcher::Domain {
                pattern: "instagram.com/direct".into(),
            }],
            ..base.clone()
        };
        let renamed = Category {
            name: "Feed".into(),
            template: Some("clockblock/instagram@1".into()),
            ..base.clone()
        };
        let t = |a: &Category, b: &Category| category_change(Some(a), Some(b), restricts);
        assert_eq!(t(&base, &more), Direction::Tighten);
        assert_eq!(t(&more, &base), Direction::Loosen);
        assert_eq!(t(&base, &excluding), Direction::Loosen);
        assert_eq!(t(&excluding, &base), Direction::Tighten);
        assert_eq!(t(&base, &renamed), Direction::Neutral);
        // Growing and shrinking at once is a loosen.
        let mixed = Category {
            excludes: excluding.excludes.clone(),
            ..more.clone()
        };
        assert_eq!(t(&base, &mixed), Direction::Loosen);
        assert_eq!(t(&excluding, &more), Direction::Tighten);
        // Creating a category with excludes only grows what it matches.
        assert_eq!(
            category_change(None, Some(&excluding), restricts),
            Direction::Tighten
        );
        assert_eq!(
            category_change(Some(&excluding), None, restricts),
            Direction::Loosen
        );
    }

    #[test]
    fn policies_are_bounded() {
        assert_eq!(Policy::Immediate.delay(), Duration::ZERO);
        let long = Policy::Delayed(Duration::from_secs(30 * 24 * 3600));
        assert_eq!(long.delay(), POLICY_DELAY_MAX);
    }

    fn earns(budget: &str, targets: &[&str], every: u64, gives: u64, at_most: u64) -> RuleDef {
        let m = |n: u64| Duration::from_secs(n * 60);
        RuleDef {
            id: "e".into(),
            name: String::new(),
            enabled: true,
            spec: RuleSpec::Earning(EarningSpec {
                budget: budget.into(),
                targets: targets
                    .iter()
                    .map(|t| TargetRef::App((*t).into()))
                    .collect(),
                results: None,
                every: Amount::Time(m(every)),
                gives: m(gives),
                at_most: m(at_most),
                keep: None,
            }),
        }
    }

    #[test]
    fn earning_more_is_looser() {
        let old = earns("social", &["anki"], 10, 5, 30);
        let d = |new: &RuleDef| rule_change(Some(&old), Some(new));
        assert_eq!(rule_change(None, Some(&old)), Direction::Loosen);
        assert_eq!(rule_change(Some(&old), None), Direction::Tighten);
        for looser in [
            earns("social", &["anki"], 9, 5, 30),
            earns("social", &["anki"], 10, 6, 30),
            earns("social", &["anki"], 10, 5, 31),
            earns("social", &["anki", "maths"], 10, 5, 30),
            earns("games", &["anki"], 10, 5, 30),
        ] {
            assert_eq!(d(&looser), Direction::Loosen, "{looser:?}");
        }
        for tighter in [
            earns("social", &["anki"], 11, 5, 30),
            earns("social", &["anki"], 10, 4, 30),
            earns("social", &["anki"], 10, 5, 20),
            // The same rate, in larger portions.
            earns("social", &["anki"], 20, 10, 30),
        ] {
            assert_eq!(d(&tighter), Direction::Tighten, "{tighter:?}");
        }
        let keep = |minutes: u64| {
            let mut r = old.clone();
            if let RuleSpec::Earning(e) = &mut r.spec {
                e.keep = Some(Duration::from_secs(minutes * 60));
            }
            r
        };
        assert_eq!(d(&keep(60)), Direction::Loosen);
        let k = |new: &RuleDef| rule_change(Some(&keep(60)), Some(new));
        assert_eq!(k(&keep(61)), Direction::Loosen);
        assert_eq!(k(&keep(59)), Direction::Tighten);
        assert_eq!(k(&old), Direction::Tighten);
        let cards = |unit: &str, every: u32| {
            let mut r = old.clone();
            if let RuleSpec::Earning(e) = &mut r.spec {
                e.targets.clear();
                e.results = Some(ResultsRef {
                    source: "anki".into(),
                    unit: unit.into(),
                });
                e.every = Amount::Results(every);
            }
            r
        };
        let c = |new: &RuleDef| rule_change(Some(&cards("cards", 20)), Some(new));
        assert_eq!(c(&cards("cards", 21)), Direction::Tighten);
        assert_eq!(c(&cards("cards", 19)), Direction::Loosen);
        assert_eq!(c(&cards("reviews", 20)), Direction::Loosen);
        assert_eq!(c(&old), Direction::Loosen);
        assert_eq!(d(&cards("cards", 20)), Direction::Loosen);
        let used = CategoryUse::of(
            &CategoryId::new("study"),
            [&RuleDef {
                spec: RuleSpec::Earning(EarningSpec {
                    targets: vec![TargetRef::Category(CategoryId::new("study"))],
                    ..match old.spec.clone() {
                        RuleSpec::Earning(e) => e,
                        _ => unreachable!(),
                    }
                }),
                ..old.clone()
            }],
        );
        assert!(used.relaxes && !used.restricts);
    }

    proptest::proptest! {
        /// Judged tighter exactly when no amount of useful time earns more.
        #[test]
        fn earning_is_compared_exactly(
            n in (1u64..12, 1u64..12, 1u64..40),
            o in (1u64..12, 1u64..12, 1u64..40),
        ) {
            let rule = |(e, g, m)| earns("b", &["a"], e, g, m);
            let spec = |r: &RuleDef| match &r.spec {
                RuleSpec::Earning(e) => e.clone(),
                _ => unreachable!(),
            };
            let (n, o) = (rule(n), rule(o));
            let never_more = (0..=500u64).all(|m| {
                let done = Duration::from_secs(m * 60);
                spec(&n).earned(done) <= spec(&o).earned(done)
            });
            let judged = rule_change(Some(&o), Some(&n)) != Direction::Loosen;
            proptest::prop_assert_eq!(judged, never_more);
        }
    }
}
