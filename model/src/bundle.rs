//! Bundles (`clockblock.bundle/v1`) and personal-scope settings
//! ([rules.md §9](../../docs/rules.md#9-ui-export-import-git-mode),
//! [ADR 0028](../../docs/adr/0028-local-first-standalone-mode.md)).

use std::collections::BTreeSet;
use std::time::Duration;

use crate::category::{Categories, Category, CategoryId, check_includes};
use crate::change::{Direction, Policy};
use crate::duration_text;
use crate::localtime::TimeOfDay;
use crate::rules::{RuleDef, TargetRef, valid_id};

pub const BUNDLE_FORMAT: &str = "clockblock.bundle/v1";

/// Firefox-family browsers whose tabs the extension enforces by domain.
pub const DEFAULT_BROWSERS: &[&str] = &[
    "app.zen-browser.zen",
    "org.mozilla.firefox",
    "org.mozilla.firefoxdeveloperedition",
    "org.mozilla.nightly",
    "io.gitlab.librewolf-community.librewolf",
];

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BypassSettings {
    /// Minimum length of the typed reason.
    pub min_reason_len: u32,
    #[serde(with = "duration_text::as_text")]
    pub default_duration: Duration,
    #[serde(with = "duration_text::as_text")]
    pub max_duration: Duration,
    /// Wait before a bypass starts (friction).
    #[serde(with = "duration_text::as_text")]
    pub delay: Duration,
}

impl Default for BypassSettings {
    fn default() -> Self {
        Self {
            min_reason_len: 10,
            default_duration: Duration::from_secs(15 * 60),
            max_duration: Duration::from_secs(60 * 60),
            delay: Duration::ZERO,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Policies {
    pub tighten: Policy,
    pub loosen: Policy,
}

impl Default for Policies {
    fn default() -> Self {
        Self {
            tighten: Policy::Immediate,
            loosen: Policy::Delayed(Duration::from_secs(24 * 3600)),
        }
    }
}

/// What a pause gives ([ADR 0048](../../docs/adr/0048-harder-pauses.md)).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PauseSettings {
    /// How long until the same pause asks again.
    #[serde(with = "duration_text::as_text")]
    pub lasts: Duration,
}

impl Default for PauseSettings {
    fn default() -> Self {
        Self {
            lasts: Duration::from_secs(15 * 60),
        }
    }
}

impl PauseSettings {
    /// Left out then: devices from before this setting refuse to read it.
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Personal-scope settings ([budgets.md §1](../../docs/budgets.md)).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// Daily reset point; weekly windows start on Monday at this time.
    pub day_start: TimeOfDay,
    pub policy: Policies,
    pub bypass: BypassSettings,
    #[serde(skip_serializing_if = "PauseSettings::is_default")]
    pub pause: PauseSettings,
    /// Apps focus mode never blocks, on top of the built-in essentials.
    pub focus_exempt_apps: Vec<String>,
    /// Browsers whose tabs an extension enforces: focus mode judges their
    /// tabs, not the app, while the extension is connected.
    pub browsers: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            day_start: TimeOfDay::from_hm(4, 0),
            policy: Policies::default(),
            bypass: BypassSettings::default(),
            pause: PauseSettings::default(),
            focus_exempt_apps: Vec::new(),
            browsers: DEFAULT_BROWSERS.iter().map(|s| (*s).to_owned()).collect(),
        }
    }
}

fn superset(new: &[String], old: &[String]) -> bool {
    let n: BTreeSet<&String> = new.iter().collect();
    old.iter().all(|s| n.contains(s))
}

/// Direction of a settings change. Moving the reset point is a loosen (it
/// can start a fresh window early).
pub fn settings_change(old: &Settings, new: &Settings) -> Direction {
    if old == new {
        return Direction::Neutral;
    }
    let (ob, nb) = (&old.bypass, &new.bypass);
    let tighter = new.day_start == old.day_start
        && new.policy.tighten.delay() <= old.policy.tighten.delay()
        && new.policy.loosen.delay() >= old.policy.loosen.delay()
        && nb.min_reason_len >= ob.min_reason_len
        && nb.max_duration <= ob.max_duration
        && nb.default_duration <= ob.default_duration
        && nb.delay >= ob.delay
        && new.pause.lasts <= old.pause.lasts
        && superset(&old.focus_exempt_apps, &new.focus_exempt_apps)
        && superset(&old.browsers, &new.browsers);
    if tighter {
        Direction::Tighten
    } else {
        Direction::Loosen
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum Owner {
    /// The device user's own rules. `user` is informational in standalone mode.
    Personal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
    },
}

/// The full desired state of one scope. Applying it diffs against the
/// current state; every difference is a change under the scope's policy.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Owner>,
    /// Absent: settings unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub rules: Vec<RuleDef>,
}

impl Bundle {
    /// Checks what serde cannot: format, unique ids, known categories,
    /// includes without cycles.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != BUNDLE_FORMAT {
            return Err(format!(
                "format {:?} is not supported (expected {BUNDLE_FORMAT:?})",
                self.format
            ));
        }
        if let Some(s) = &self.settings {
            let minutes = 1..=24 * 60;
            if !minutes.contains(&(s.pause.lasts.as_secs() / 60)) {
                return Err("settings: `pause.lasts` must be 1 min to 24 h".into());
            }
        }
        let mut cats = BTreeSet::new();
        for c in &self.categories {
            if !valid_id(&c.id.0) {
                return Err(format!(
                    "category id {:?}: use 1-64 lower-case letters, digits, '-' or '_'",
                    c.id.0
                ));
            }
            if !cats.insert(&c.id) {
                return Err(format!("category {} is defined twice", c.id.0));
            }
        }
        let by_id: Categories = self
            .categories
            .iter()
            .map(|c| (c.id.clone(), c.clone()))
            .collect();
        check_includes(&by_id)?;
        let mut ids = BTreeSet::new();
        for r in &self.rules {
            r.validate()?;
            if !ids.insert(&r.id) {
                return Err(format!("rule {} is defined twice", r.id));
            }
            for t in r.spec.target_refs() {
                if let TargetRef::Category(c) = t {
                    if !cats.contains(c) {
                        return Err(format!("rule {}: unknown category {}", r.id, c.0));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn category(&self, id: &CategoryId) -> Option<&Category> {
        self.categories.iter().find(|c| &c.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"{
      "format": "clockblock.bundle/v1",
      "owner": { "kind": "personal" },
      "settings": { "day_start": "05:00", "bypass": { "max_duration": "30m" } },
      "categories": [
        { "id": "social", "name": "Social",
          "matchers": [ { "kind": "domain", "pattern": "bsky.app" },
                        { "kind": "app_id", "pattern": "com.instagram.android" } ] }
      ],
      "rules": [
        { "id": "social-daily", "type": "budget",
          "spec": { "targets": [ { "category": "social" } ], "limit": "1h" } },
        { "id": "bedtime", "name": "Bedtime", "type": "schedule",
          "spec": { "targets": [ { "category": "social" }, { "domain": "youtube.com" } ],
                    "when": [ { "start": "23:00", "end": "07:00" } ] } },
        { "id": "docs", "type": "exception",
          "spec": { "targets": [ { "domain": "docs.rs" } ], "overrides": [ "focus", { "rule": "bedtime" } ] } }
      ]
    }"#;

    #[test]
    fn example_parses_validates_and_round_trips() {
        let b: Bundle = serde_json::from_str(EXAMPLE).unwrap();
        b.validate().unwrap();
        let s = b.settings.as_ref().unwrap();
        assert_eq!(s.day_start, TimeOfDay::from_hm(5, 0));
        assert_eq!(s.bypass.max_duration, Duration::from_secs(1800));
        assert_eq!(s.bypass.min_reason_len, 10); // default kept
        assert_eq!(b.rules[0].label(), "social-daily");
        let again: Bundle = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(again, b);
    }

    #[test]
    fn typos_and_bad_references_are_errors() {
        let typo = EXAMPLE.replace("\"limit\"", "\"limt\"");
        let err = serde_json::from_str::<Bundle>(&typo)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("social-daily") && err.contains("limt"),
            "{err}"
        );

        let unknown = EXAMPLE.replace(
            "{ \"category\": \"social\" } ], \"limit\"",
            "{ \"category\": \"video\" } ], \"limit\"",
        );
        let b: Bundle = serde_json::from_str(&unknown).unwrap();
        assert!(b.validate().unwrap_err().contains("unknown category video"));

        let dup = EXAMPLE.replace("\"id\": \"bedtime\"", "\"id\": \"social-daily\"");
        let b: Bundle = serde_json::from_str(&dup).unwrap();
        assert!(b.validate().unwrap_err().contains("defined twice"));

        let future = EXAMPLE.replace(
            "\"type\": \"budget\"",
            "\"type\": \"budget\", \"schema_version\": 2",
        );
        assert!(serde_json::from_str::<Bundle>(&future).is_err());

        let looped = EXAMPLE.replace(
            "\"name\": \"Social\",",
            "\"name\": \"Social\", \"includes\": [\"social\"],",
        );
        let b: Bundle = serde_json::from_str(&looped).unwrap();
        assert!(b.validate().unwrap_err().contains("social → social"));
        let dangling = EXAMPLE.replace(
            "\"name\": \"Social\",",
            "\"name\": \"Social\", \"includes\": [\"video\"],",
        );
        let b: Bundle = serde_json::from_str(&dangling).unwrap();
        assert!(b.validate().unwrap_err().contains("unknown category video"));

        let format = EXAMPLE.replace("bundle/v1", "bundle/v9");
        let b: Bundle = serde_json::from_str(&format).unwrap();
        assert!(b.validate().is_err());
    }

    #[test]
    fn settings_direction() {
        let base = Settings::default();
        let mut longer = base.clone();
        longer.policy.loosen = Policy::Delayed(Duration::from_secs(48 * 3600));
        assert_eq!(settings_change(&base, &longer), Direction::Tighten);
        assert_eq!(settings_change(&longer, &base), Direction::Loosen);
        let mut moved = base.clone();
        moved.day_start = TimeOfDay::from_hm(6, 0);
        assert_eq!(settings_change(&base, &moved), Direction::Loosen);
        let mut exempt = base.clone();
        exempt
            .focus_exempt_apps
            .push("com.valvesoftware.steam".into());
        assert_eq!(settings_change(&base, &exempt), Direction::Loosen);
        assert_eq!(settings_change(&exempt, &base), Direction::Tighten);
        assert_eq!(settings_change(&base, &base.clone()), Direction::Neutral);
    }
}
