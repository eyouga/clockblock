//! Rule precedence for one target at one instant
//! ([rules.md §4](../../docs/rules.md), [ADR 0010](../../docs/adr/0010-rule-precedence.md)).
//!
//! The caller has already:
//! - computed each applicable rule's level (budgets use usage and leases),
//! - received, per exception, the rule lineages it may override (computed by
//!   the server from grants: its author holds `loosen_rules` over the subject
//!   through that rule's owner).
//!
//! This module only combines them. It is pure and order-independent.
//! Rule ids here are **lineage** ids.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use crate::ids::LineageId;
use crate::level::Level;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseOutcome {
    pub rule: LineageId,
    pub level: Level,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionOutcome {
    pub rule: LineageId,
    pub priority: i32,
    /// Usually `Allow` or `Warn`.
    pub level: Level,
    /// Base rules this exception may override.
    pub may_override: BTreeSet<LineageId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub level: Level,
    /// Base rules that set the final level (sorted).
    pub because: Vec<LineageId>,
    /// Exceptions that relaxed one of those rules (sorted).
    pub exceptions: Vec<LineageId>,
}

/// 1. Per base rule, the exceptions that may override it compete: highest
///    priority, then more restrictive level, then lowest id. If the winner is
///    laxer than the rule, it replaces the rule's level.
/// 2. The strictest per-rule level wins. An exception never touches a rule
///    outside its author's reach.
pub fn resolve(base: &[BaseOutcome], exceptions: &[ExceptionOutcome]) -> Decision {
    let per_rule: Vec<(Level, LineageId, Option<LineageId>)> = base
        .iter()
        .map(|b| {
            let winner = exceptions
                .iter()
                .filter(|e| e.may_override.contains(&b.rule))
                .max_by(|x, y| {
                    x.priority
                        .cmp(&y.priority)
                        .then_with(|| x.level.cmp_strictness(&y.level))
                        .then_with(|| y.rule.cmp(&x.rule))
                });
            match winner {
                Some(e) if b.level.is_stricter_than(&e.level) => {
                    (e.level.clone(), b.rule, Some(e.rule))
                }
                _ => (b.level.clone(), b.rule, None),
            }
        })
        .collect();

    let level = crate::level::strictest(per_rule.iter().map(|(l, _, _)| l));
    if level == Level::Allow && per_rule.iter().all(|(_, _, e)| e.is_none()) {
        return Decision {
            level,
            because: Vec::new(),
            exceptions: Vec::new(),
        };
    }

    let at_level = per_rule
        .iter()
        .filter(|(l, _, _)| l.cmp_strictness(&level) == Ordering::Equal);
    let mut because: Vec<LineageId> = at_level.clone().map(|(_, r, _)| *r).collect();
    let mut exc: Vec<LineageId> = at_level.filter_map(|(_, _, e)| *e).collect();
    because.sort();
    because.dedup();
    exc.sort();
    exc.dedup();
    Decision {
        level,
        because,
        exceptions: exc,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ids(n: usize) -> Vec<LineageId> {
        let mut v: Vec<LineageId> = (0..n).map(|_| LineageId::random()).collect();
        v.sort();
        v
    }

    fn base(rule: LineageId, level: Level) -> BaseOutcome {
        BaseOutcome { rule, level }
    }

    fn exc(rule: LineageId, priority: i32, level: Level, may: &[LineageId]) -> ExceptionOutcome {
        ExceptionOutcome {
            rule,
            priority,
            level,
            may_override: may.iter().copied().collect(),
        }
    }

    #[test]
    fn most_restrictive_wins() {
        let r = ids(2);
        let d = resolve(&[base(r[0], Level::Warn), base(r[1], Level::Block)], &[]);
        assert_eq!(d.level, Level::Block);
        assert_eq!(d.because, vec![r[1]]);
    }

    #[test]
    fn exception_relaxes_only_what_it_may_override() {
        // Guardian block (r0) and personal block (r1); the child's exception
        // may only override the personal one: still blocked by r0.
        let r = ids(3);
        let d = resolve(
            &[base(r[0], Level::Block), base(r[1], Level::Block)],
            &[exc(r[2], 10, Level::Allow, &[r[1]])],
        );
        assert_eq!(d.level, Level::Block);
        assert_eq!(d.because, vec![r[0]]);
        assert!(d.exceptions.is_empty());
    }

    #[test]
    fn peer_exception_does_not_lift_guardian_friction() {
        // Review finding 9: the exception may override the friend's Block but
        // not the guardian's Friction.
        let r = ids(3);
        let friction = Level::Friction(crate::level::FrictionKind::Confirm);
        let d = resolve(
            &[base(r[0], Level::Block), base(r[1], friction.clone())],
            &[exc(r[2], 0, Level::Allow, &[r[0]])],
        );
        assert_eq!(d.level, friction);
        assert_eq!(d.because, vec![r[1]]);
    }

    #[test]
    fn two_authorised_exceptions_combine() {
        let r = ids(4);
        let d = resolve(
            &[base(r[0], Level::Block), base(r[1], Level::Block)],
            &[
                exc(r[2], 0, Level::Allow, &[r[0]]),
                exc(r[3], 0, Level::Warn, &[r[1]]),
            ],
        );
        assert_eq!(d.level, Level::Warn);
        assert_eq!(d.exceptions, vec![r[3]]);
    }

    #[test]
    fn school_app_allowed() {
        let r = ids(2);
        let d = resolve(
            &[base(r[0], Level::Block)],
            &[exc(r[1], 0, Level::Allow, &[r[0]])],
        );
        assert_eq!(d.level, Level::Allow);
        assert_eq!(d.exceptions, vec![r[1]]);
    }

    #[test]
    fn equal_priority_more_restrictive_exception_wins() {
        let r = ids(3);
        let b = [base(r[0], Level::Block)];
        let allow = exc(r[1], 5, Level::Allow, &[r[0]]);
        let warn = exc(r[2], 5, Level::Warn, &[r[0]]);
        assert_eq!(
            resolve(&b, &[allow.clone(), warn.clone()]).level,
            Level::Warn
        );
        assert_eq!(resolve(&b, &[warn, allow]).level, Level::Warn);
    }

    #[test]
    fn higher_priority_wins_even_if_laxer() {
        let r = ids(3);
        let b = [base(r[0], Level::Block)];
        let d = resolve(
            &b,
            &[
                exc(r[2], 1, Level::Warn, &[r[0]]),
                exc(r[1], 9, Level::Allow, &[r[0]]),
            ],
        );
        assert_eq!(d.level, Level::Allow);
    }

    #[test]
    fn exception_never_tightens() {
        let r = ids(2);
        let d = resolve(
            &[base(r[0], Level::Allow)],
            &[exc(r[1], 0, Level::Block, &[r[0]])],
        );
        assert_eq!(d.level, Level::Allow);
    }

    fn arb_level() -> impl Strategy<Value = Level> {
        prop_oneof![
            Just(Level::Allow),
            Just(Level::Warn),
            Just(Level::Friction(crate::level::FrictionKind::Confirm)),
            (1u64..600).prop_map(|s| Level::Friction(crate::level::FrictionKind::Delay {
                delay: std::time::Duration::from_secs(s)
            })),
            Just(Level::Block),
        ]
    }

    fn build(
        levels: &[Level],
        excs: &[(i8, Level, u8)],
    ) -> (Vec<BaseOutcome>, Vec<ExceptionOutcome>) {
        let r = ids(levels.len() + excs.len());
        let b: Vec<_> = levels
            .iter()
            .enumerate()
            .map(|(i, l)| base(r[i], l.clone()))
            .collect();
        let e = excs
            .iter()
            .enumerate()
            .map(|(i, (p, l, mask))| ExceptionOutcome {
                rule: r[levels.len() + i],
                priority: *p as i32,
                level: l.clone(),
                may_override: b
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| mask & (1 << (j % 8)) != 0)
                    .map(|(_, x)| x.rule)
                    .collect(),
            })
            .collect();
        (b, e)
    }

    proptest! {
        #[test]
        fn order_independent(
            levels in prop::collection::vec(arb_level(), 0..6),
            excs in prop::collection::vec((any::<i8>(), arb_level(), any::<u8>()), 0..4),
        ) {
            let (b, e) = build(&levels, &excs);
            let a = resolve(&b, &e);
            let mut br = b.clone(); br.reverse();
            let mut er = e.clone(); er.reverse();
            prop_assert_eq!(a, resolve(&br, &er));
        }

        /// Never stricter than without exceptions; never laxer than any rule
        /// no exception may override.
        #[test]
        fn exceptions_only_relax_within_reach(
            levels in prop::collection::vec(arb_level(), 1..6),
            excs in prop::collection::vec((any::<i8>(), arb_level(), any::<u8>()), 0..4),
        ) {
            let (b, e) = build(&levels, &excs);
            let d = resolve(&b, &e);
            prop_assert!(!d.level.is_stricter_than(&resolve(&b, &[]).level));
            let untouchable = crate::level::strictest(
                b.iter().filter(|x| !e.iter().any(|ex| ex.may_override.contains(&x.rule))).map(|x| &x.level));
            prop_assert!(!untouchable.is_stricter_than(&d.level));
        }
    }
}
