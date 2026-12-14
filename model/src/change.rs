//! Direction of a change and change policies
//! ([rules.md §6.2–§6.3](../../docs/rules.md#62-direction)).
//!
//! Direction is computed **structurally** from the old and new definitions.
//! Anything that is not provably tighter (or without effect) is a loosen.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::category::{Category, Matcher};
use crate::duration_text;
use crate::level::Level;
use crate::localtime::covers;
use crate::rules::{BudgetSpec, Escalation, RuleDef, RuleKind, RuleSpec, TargetRef};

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
    !old.is_stricter_than(new)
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
    new_limit: Duration,
    old: &Escalation,
    old_limit: Duration,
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
        && n.limit <= o.limit
        && n.window == o.window
        && n.day_start == o.day_start
        && (n.combined || !o.combined)
        && (n.overuse == o.overuse || n.overuse == crate::rules::Overuse::Debt)
        && escalation_at_least(&n.levels, n.limit, &o.levels, o.limit)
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
        _ => false,
    }
}

fn add(spec: Option<&RuleSpec>) -> Direction {
    match spec {
        None => Direction::Neutral,
        Some(s) if s.kind() == RuleKind::Exception => Direction::Loosen,
        Some(_) => Direction::Tighten,
    }
}

fn remove(spec: Option<&RuleSpec>) -> Direction {
    match spec {
        None => Direction::Neutral,
        Some(s) if s.kind() == RuleKind::Exception => Direction::Tighten,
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
/// schedule targets) or to relax (exception targets, focus allowlists).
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
                    RuleKind::Focus | RuleKind::Exception => u.relaxes = true,
                }
            }
        }
        u
    }
}

/// Direction of replacing a category's matchers. Adding matchers tightens
/// what restricts and loosens what relaxes; removing does the opposite.
pub fn category_change(
    old: Option<&Category>,
    new: Option<&Category>,
    used: CategoryUse,
) -> Direction {
    let set = |c: Option<&Category>| -> BTreeSet<Matcher> {
        c.map(|c| c.matchers.iter().cloned().collect())
            .unwrap_or_default()
    };
    let (o, n) = (set(old), set(new));
    let added = n.difference(&o).next().is_some();
    let removed = o.difference(&n).next().is_some();
    let mut d = Direction::Neutral;
    if added {
        d = d.and(if used.relaxes {
            Direction::Loosen
        } else {
            Direction::Tighten
        });
    }
    if removed {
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
    use crate::category::CategoryId;
    use crate::level::FrictionKind;
    use crate::localtime::{TimeRange, Window};
    use crate::rules::{
        EscalationPreset, EscalationStep, ExceptionLevel, ExceptionSpec, FocusSpec, Overuse,
        ScheduleSpec,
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
                limit: Duration::from_secs(limit_min * 60),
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
            name: String::new(),
            preset: None,
            matchers: ds
                .iter()
                .map(|d| Matcher::Domain {
                    pattern: (*d).into(),
                })
                .collect(),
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
    }

    #[test]
    fn policies_are_bounded() {
        assert_eq!(Policy::Immediate.delay(), Duration::ZERO);
        let long = Policy::Delayed(Duration::from_secs(30 * 24 * 3600));
        assert_eq!(long.delay(), POLICY_DELAY_MAX);
    }
}
