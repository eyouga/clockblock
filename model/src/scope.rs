//! A scope's items, and how a desired state differs from it, item by item
//! ([rules.md §6](../../docs/rules.md#6-change-requests),
//! [ADR 0039](../../docs/adr/0039-personal-sync.md)).
//!
//! The core (standalone, and edits on an enrolled device) and the server
//! (the authority once a device is enrolled) both judge changes here, so
//! they always agree on what tightens and what loosens.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::bundle::{Policies, Settings, settings_change};
use crate::category::{self, Categories, Category, CategoryId};
use crate::change::{CategoryUse, Direction, category_change, rule_change};
use crate::rules::{OverrideRef, RuleDef, RuleKind, RuleSpec};

/// What a scope is made of. `settings` is a single item, id `settings`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Settings,
    Category,
    Rule,
}

impl ItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemKind::Settings => "settings",
            ItemKind::Category => "category",
            ItemKind::Rule => "rule",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "settings" => Some(ItemKind::Settings),
            "category" => Some(ItemKind::Category),
            "rule" => Some(ItemKind::Rule),
            _ => None,
        }
    }
}

/// The id of the settings item.
pub const SETTINGS_ID: &str = "settings";

/// The applied state of a scope. Categories are copies: presets already
/// expanded ([ADR 0035](../../docs/adr/0035-category-includes-templates-site-sections.md)).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    pub settings: Settings,
    pub categories: Categories,
    /// In their order.
    pub rules: Vec<RuleDef>,
}

/// One item that differs between the scope and the desired state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposed {
    pub kind: ItemKind,
    pub id: String,
    /// The new definition as JSON; `None` removes the item.
    pub new_def: Option<String>,
    pub direction: Direction,
    /// `add budget rule social`, `change settings`…
    pub summary: String,
}

impl Proposed {
    /// The summary with its direction: `remove rule social (loosen)`.
    pub fn described(&self) -> String {
        format!("{} ({})", self.summary, direction_name(self.direction))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub proposed: Vec<Proposed>,
    /// Items the desired state names with their current definition.
    pub unchanged: Vec<(ItemKind, String)>,
}

/// The desired state of a scope: like a bundle, settings absent meaning
/// unchanged. Categories must be copies.
#[derive(Debug, Clone, Copy)]
pub struct Desired<'a> {
    pub settings: Option<&'a Settings>,
    pub categories: &'a Categories,
    pub rules: &'a [RuleDef],
}

fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("definitions always serialize")
}

/// Every difference between `current` and `desired`, each judged
/// ([rules.md §6.2](../../docs/rules.md#62-direction)). Items `desired`
/// leaves out are removed: it is a full state.
pub fn plan(current: &Scope, desired: Desired<'_>) -> Plan {
    let mut plan = Plan::default();

    if let Some(s) = desired.settings {
        if *s == current.settings {
            plan.unchanged
                .push((ItemKind::Settings, SETTINGS_ID.to_owned()));
        } else {
            plan.proposed.push(Proposed {
                kind: ItemKind::Settings,
                id: SETTINGS_ID.into(),
                new_def: Some(json(s)),
                direction: settings_change(&current.settings, s),
                summary: "change settings".into(),
            });
        }
    }

    let cur_rules: BTreeMap<&str, &RuleDef> =
        current.rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let new_rules: BTreeMap<&str, &RuleDef> =
        desired.rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let all_defs: Vec<&RuleDef> = cur_rules
        .values()
        .chain(new_rules.values())
        .copied()
        .collect();

    let (old_cats, new_cats) = (&current.categories, desired.categories);
    let cat_ids: BTreeSet<&CategoryId> = old_cats.keys().chain(new_cats.keys()).collect();
    for id in cat_ids {
        let (old, new) = (old_cats.get(id), new_cats.get(id));
        if old == new {
            plan.unchanged.push((ItemKind::Category, id.0.clone()));
            continue;
        }
        // A change reaches every category that includes this one.
        let used = std::iter::once(id.clone())
            .chain(category::ancestors(old_cats, id))
            .chain(category::ancestors(new_cats, id))
            .fold(CategoryUse::default(), |u, c| {
                u.or(CategoryUse::of(&c, all_defs.iter().copied()))
            });
        let summary = match (old, new) {
            (None, _) => format!("add category {}", id.0),
            (_, None) => format!("remove category {}", id.0),
            _ => format!("change category {}", id.0),
        };
        plan.proposed.push(Proposed {
            kind: ItemKind::Category,
            id: id.0.clone(),
            new_def: new.map(json),
            direction: category_change(old, new, used),
            summary,
        });
    }

    let rule_ids: BTreeSet<&str> = cur_rules.keys().chain(new_rules.keys()).copied().collect();
    for id in rule_ids {
        let (old, new) = (cur_rules.get(id).copied(), new_rules.get(id).copied());
        if old == new {
            plan.unchanged.push((ItemKind::Rule, id.to_owned()));
            continue;
        }
        let summary = match (old, new) {
            (None, Some(n)) => format!("add {} rule {id}", kind_name(n.spec.kind())),
            (Some(_), None) => format!("remove rule {id}"),
            (Some(o), Some(n)) if o.enabled && !n.enabled => format!("disable rule {id}"),
            (Some(o), Some(n)) if !o.enabled && n.enabled => format!("enable rule {id}"),
            _ => format!("change rule {id}"),
        };
        plan.proposed.push(Proposed {
            kind: ItemKind::Rule,
            id: id.to_owned(),
            new_def: new.map(json),
            direction: rule_change(old, new),
            summary,
        });
    }
    plan
}

/// Two devices' versions of one category, merged when a device joins
/// ([ADR 0039](../../docs/adr/0039-personal-sync.md)): everything either
/// matches, minus only what both exclude. It can only grow, so it never
/// drops what `kept` already covered. Name and template stay `kept`'s.
pub fn union_category(kept: &Category, other: &Category) -> Category {
    let mut c = kept.clone();
    for m in &other.matchers {
        if !c.matchers.contains(m) {
            c.matchers.push(m.clone());
        }
    }
    for i in &other.includes {
        if !c.includes.contains(i) && i != &c.id {
            c.includes.push(i.clone());
        }
    }
    c.excludes.retain(|x| other.excludes.contains(x));
    c
}

/// `base`, or `base-2`, `base-3`… : the first id `taken` refuses, within
/// [`crate::rules::valid_id`]'s 64 characters. For a joining device's rule
/// that clashes with another rule of the same id (ADR 0039).
pub fn free_id(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    let stem: String = base.chars().take(56).collect();
    let stem = stem.trim_end_matches(['-', '_']);
    (2u32..)
        .map(|n| format!("{stem}-{n}"))
        .find(|id| !taken(id))
        .expect("some id is free")
}

/// Points an exception's `overrides` and an earning rule's `budget` at
/// renamed rules (old id → new id).
pub fn rename_rule_refs(rule: &mut RuleDef, renamed: &BTreeMap<String, String>) {
    let follow = |id: &mut String| {
        if let Some(new) = renamed.get(id.as_str()) {
            id.clone_from(new);
        }
    };
    match &mut rule.spec {
        RuleSpec::Exception(e) => {
            for o in &mut e.overrides {
                if let OverrideRef::Rule { rule } = o {
                    follow(rule);
                }
            }
        }
        RuleSpec::Earning(e) => follow(&mut e.budget),
        _ => {}
    }
}

/// How long a change waits under `policy`
/// ([rules.md §6.3](../../docs/rules.md#63-policies)). `neutral` never
/// waits; in dev mode nothing does
/// ([ADR 0036](../../docs/adr/0036-dev-mode.md)).
pub fn delay(direction: Direction, policy: &Policies, dev_mode: bool) -> Duration {
    match direction {
        _ if dev_mode => Duration::ZERO,
        Direction::Neutral => Duration::ZERO,
        Direction::Tighten => policy.tighten.delay(),
        Direction::Loosen => policy.loosen.delay(),
    }
}

pub fn kind_name(k: RuleKind) -> &'static str {
    match k {
        RuleKind::Budget => "budget",
        RuleKind::Schedule => "schedule",
        RuleKind::Focus => "focus",
        RuleKind::Exception => "exception",
        RuleKind::Earning => "earning",
    }
}

pub fn direction_name(d: Direction) -> &'static str {
    match d {
        Direction::Neutral => "no effect",
        Direction::Tighten => "tighten",
        Direction::Loosen => "loosen",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_ids_count_up() {
        let taken = ["budget", "budget-2", "x"];
        let t = |id: &str| taken.contains(&id);
        assert_eq!(free_id("social", t), "social");
        assert_eq!(free_id("budget", t), "budget-3");
        let long = "a".repeat(64);
        let id = free_id(&long, |id| id == long);
        assert_eq!(id, format!("{}-2", "a".repeat(56)));
        assert!(crate::rules::valid_id(&id));
    }

    #[test]
    fn exceptions_follow_renamed_rules() {
        let mut r: RuleDef = serde_json::from_value(serde_json::json!({
            "id": "keep", "type": "exception",
            "spec": { "targets": [ { "category": "chat" } ],
                      "overrides": [ { "rule": "budget" }, { "rule": "other" }, "focus" ] }
        }))
        .unwrap();
        let renamed = BTreeMap::from([("budget".to_owned(), "budget-2".to_owned())]);
        rename_rule_refs(&mut r, &renamed);
        let RuleSpec::Exception(e) = &r.spec else {
            panic!()
        };
        assert_eq!(
            e.overrides,
            [
                OverrideRef::Rule {
                    rule: "budget-2".into()
                },
                OverrideRef::Rule {
                    rule: "other".into()
                },
                OverrideRef::Kind(RuleKind::Focus),
            ]
        );
    }
    use crate::bundle::Bundle;

    fn bundle(json: &str) -> Bundle {
        let b: Bundle = serde_json::from_str(json).unwrap();
        b.validate().unwrap();
        b
    }

    fn scope_of(b: &Bundle) -> Scope {
        Scope {
            settings: b.settings.clone().unwrap_or_default(),
            categories: b
                .categories
                .iter()
                .map(|c| (c.id.clone(), c.clone()))
                .collect(),
            rules: b.rules.clone(),
        }
    }

    fn desired(b: &Bundle) -> (Option<&Settings>, Categories, &[RuleDef]) {
        let cats = b
            .categories
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect();
        (b.settings.as_ref(), cats, &b.rules)
    }

    const BASE: &str = r#"{ "format": "clockblock.bundle/v1",
      "categories": [ { "id": "social", "name": "Social",
                        "matchers": [ { "kind": "domain", "pattern": "bsky.app" } ] } ],
      "rules": [ { "id": "social-daily", "type": "budget",
                   "spec": { "targets": [ { "category": "social" } ], "limit": "1h" } } ] }"#;

    fn run(current: &str, wanted: &str) -> Plan {
        let (cur, want) = (bundle(current), bundle(wanted));
        let (s, cats, rules) = desired(&want);
        plan(
            &scope_of(&cur),
            Desired {
                settings: s,
                categories: &cats,
                rules,
            },
        )
    }

    fn directions(p: &Plan) -> Vec<(String, Direction)> {
        p.proposed
            .iter()
            .map(|c| (c.described(), c.direction))
            .collect()
    }

    #[test]
    fn the_same_state_changes_nothing() {
        let p = run(BASE, BASE);
        assert!(p.proposed.is_empty());
        assert_eq!(
            p.unchanged,
            [
                (ItemKind::Category, "social".to_owned()),
                (ItemKind::Rule, "social-daily".to_owned())
            ]
        );
    }

    #[test]
    fn each_item_is_judged() {
        let stricter = BASE
            .replace("\"1h\"", "\"30m\"")
            .replace(r#"{ "kind": "domain", "pattern": "bsky.app" }"#,
                     r#"{ "kind": "domain", "pattern": "bsky.app" }, { "kind": "domain", "pattern": "x.com" }"#);
        assert_eq!(
            directions(&run(BASE, &stricter)),
            [
                (
                    "change category social (tighten)".into(),
                    Direction::Tighten
                ),
                (
                    "change rule social-daily (tighten)".into(),
                    Direction::Tighten
                ),
            ]
        );
        let emptied = r#"{ "format": "clockblock.bundle/v1" }"#;
        assert_eq!(
            directions(&run(BASE, emptied)),
            [
                ("remove category social (loosen)".into(), Direction::Loosen),
                (
                    "remove rule social-daily (loosen)".into(),
                    Direction::Loosen
                ),
            ]
        );
        let with_settings = BASE.replace(
            "\"format\": \"clockblock.bundle/v1\",",
            "\"format\": \"clockblock.bundle/v1\", \"settings\": { \"day_start\": \"06:00\" },",
        );
        let p = run(BASE, &with_settings);
        assert_eq!(p.proposed.len(), 1);
        assert_eq!(
            (p.proposed[0].kind, p.proposed[0].direction),
            (ItemKind::Settings, Direction::Loosen)
        );
    }

    #[test]
    fn a_union_only_grows() {
        let mac: Category = serde_json::from_str(
            r#"{ "id": "social", "name": "Social",
                 "matchers": [ { "kind": "domain", "pattern": "bsky.app" },
                               { "kind": "app_id", "pattern": "com.tinyspeck.slackmacgap" } ],
                 "excludes": [ { "kind": "domain", "pattern": "x.com" },
                               { "kind": "domain", "pattern": "docs.rs" } ] }"#,
        )
        .unwrap();
        let phone: Category = serde_json::from_str(
            r#"{ "id": "social", "name": "Social apps", "includes": ["video"],
                 "matchers": [ { "kind": "domain", "pattern": "bsky.app" },
                               { "kind": "app_id", "pattern": "com.instagram.android" } ],
                 "excludes": [ { "kind": "domain", "pattern": "docs.rs" } ] }"#,
        )
        .unwrap();
        let u = union_category(&mac, &phone);
        assert_eq!(u.name, "Social");
        assert_eq!(u.matchers.len(), 3);
        assert_eq!(u.includes, [CategoryId("video".into())]);
        assert_eq!(u.excludes, phone.excludes);
        let used = CategoryUse {
            restricts: true,
            relaxes: false,
        };
        assert_eq!(
            category_change(Some(&mac), Some(&u), used),
            Direction::Tighten
        );
        assert_eq!(union_category(&u, &u), u);
    }

    #[test]
    fn item_kinds_read_back() {
        for k in [ItemKind::Settings, ItemKind::Category, ItemKind::Rule] {
            assert_eq!(ItemKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(ItemKind::parse("circle"), None);
    }
}
