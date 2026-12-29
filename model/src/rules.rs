//! Rule definitions and per-target evaluation
//! ([rules.md §2–§5](../../docs/rules.md)).
//!
//! A [`Ruleset`] is what one device enforces: categories plus rules. The
//! caller (the core) supplies the local time, usage counters and which apps
//! focus mode must leave alone; [`Ruleset::evaluate`] returns the decision
//! for one target with its "because" chain. Precedence itself is
//! [`crate::precedence::resolve`].

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Duration;

use crate::category::{self, Categories, CategoryId, app_matches, domain_matches};
use crate::duration_text;
use crate::ids::LineageId;
use crate::level::{FrictionKind, Level, strictest};
use crate::localtime::{LocalDateTime, TimeOfDay, TimeRange, Window, any_contains};
use crate::precedence::{BaseOutcome, Decision, ExceptionOutcome, resolve};
use crate::target::{Target, normalize_app, normalize_site, split_site};

/// What a rule points at. In bundles: `{category: social}`, `{app: com.x}`,
/// `{domain: youtube.com}` (domains include their subdomains and may carry
/// a path section: `{domain: instagram.com/direct}`; so may an Android app:
/// `{app: com.instagram.android/reels}`).
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TargetRef {
    Category(CategoryId),
    App(String),
    Domain(String),
}

impl TargetRef {
    pub fn matches(&self, t: &Target, cats: &Categories) -> bool {
        match (self, t) {
            (TargetRef::Category(id), _) => category::matches(cats, id, t),
            (TargetRef::App(a), Target::App { platform_id }) => app_matches(a, platform_id),
            (TargetRef::Domain(d), Target::Domain { host }) => domain_matches(d, host),
            _ => false,
        }
    }

    /// Concrete targets an enforcer needs to know about.
    pub fn expand(&self, cats: &Categories) -> Vec<Target> {
        match self {
            TargetRef::Category(id) => category::targets(cats, id).into_iter().collect(),
            TargetRef::App(a) => vec![Target::app(a.as_str())],
            TargetRef::Domain(d) => vec![Target::domain(d)],
        }
    }
}

fn any_matches(refs: &[TargetRef], t: &Target, cats: &Categories) -> bool {
    refs.iter().any(|r| r.matches(t, cats))
}

// ---- Rule specs -------------------------------------------------------------

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    Budget,
    Schedule,
    Focus,
    Exception,
    Earning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overuse {
    Report,
    #[default]
    Debt,
}

/// One escalation step: from `percent` of the limit plus `plus`, `level`
/// applies ([rules.md §2 "Escalation profile"](../../docs/rules.md#escalation-profile)).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EscalationStep {
    pub percent: u32,
    #[serde(
        default,
        with = "duration_text::as_text",
        skip_serializing_if = "Duration::is_zero"
    )]
    pub plus: Duration,
    pub level: Level,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EscalationPreset {
    /// Warn only.
    Gentle,
    /// Warn at 80 %, 60 s friction at 100 % with one more minute, then block.
    #[default]
    Default,
    /// Warn at 80 %, block at 100 %.
    Strict,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Escalation {
    Preset(EscalationPreset),
    Steps(Vec<EscalationStep>),
}

impl Default for Escalation {
    fn default() -> Self {
        Escalation::Preset(EscalationPreset::Default)
    }
}

fn step(percent: u32, plus_secs: u64, level: Level) -> EscalationStep {
    EscalationStep {
        percent,
        plus: Duration::from_secs(plus_secs),
        level,
    }
}

impl Escalation {
    pub fn steps(&self) -> Cow<'_, [EscalationStep]> {
        let delay = |s| {
            Level::Friction(FrictionKind::Delay {
                delay: Duration::from_secs(s),
            })
        };
        match self {
            Escalation::Steps(s) => Cow::Borrowed(s),
            Escalation::Preset(p) => Cow::Owned(match p {
                EscalationPreset::Gentle => {
                    vec![step(80, 0, Level::Warn), step(100, 0, Level::Warn)]
                }
                EscalationPreset::Default => vec![
                    step(80, 0, Level::Warn),
                    step(100, 0, delay(60)),
                    step(100, 60, Level::Block),
                ],
                EscalationPreset::Strict => {
                    vec![step(80, 0, Level::Warn), step(100, 0, Level::Block)]
                }
            }),
        }
    }

    /// Usage from which a step applies.
    pub fn threshold(s: &EscalationStep, limit: Duration) -> Duration {
        let pct = limit.as_millis() * u128::from(s.percent) / 100;
        Duration::from_millis(pct.min(u128::from(u64::MAX)) as u64) + s.plus
    }

    /// Level for `used` out of `limit`: the strictest step reached.
    pub fn level(&self, used: Duration, limit: Duration) -> Level {
        let steps = self.steps();
        let reached: Vec<&Level> = steps
            .iter()
            .filter(|s| used >= Self::threshold(s, limit))
            .map(|s| &s.level)
            .collect();
        strictest(reached)
    }

    /// Usage at which the limit is reached for good (the first `Block`), for
    /// "time left" displays. `None` if the profile never blocks.
    pub fn block_at(&self, limit: Duration) -> Option<Duration> {
        self.steps()
            .iter()
            .filter(|s| s.level == Level::Block)
            .map(|s| Self::threshold(s, limit))
            .min()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetSpec {
    pub targets: Vec<TargetRef>,
    #[serde(with = "duration_text::as_text")]
    pub limit: Duration,
    #[serde(default = "default_window")]
    pub window: Window,
    #[serde(default = "yes")]
    pub combined: bool,
    #[serde(default)]
    pub levels: Escalation,
    #[serde(default)]
    pub overuse: Overuse,
    /// Overrides the scope's `day_start` for this rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_start: Option<TimeOfDay>,
}

fn default_window() -> Window {
    Window::Day
}

fn yes() -> bool {
    true
}

fn block() -> Level {
    Level::Block
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSpec {
    pub targets: Vec<TargetRef>,
    pub when: Vec<TimeRange>,
    #[serde(default = "block")]
    pub level: Level,
}

/// Allowlist mode: while `when` holds, everything not in `allow_only` gets
/// `level`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusSpec {
    pub allow_only: Vec<TargetRef>,
    pub when: Vec<TimeRange>,
    #[serde(default = "block")]
    pub level: Level,
}

/// What an exception may relax: a rule type or one rule (by bundle id).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum OverrideRef {
    Kind(RuleKind),
    Rule { rule: String },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExceptionSpec {
    pub targets: Vec<TargetRef>,
    /// Empty = always.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<TimeRange>,
    #[serde(default)]
    pub priority: i32,
    /// Empty = every budget, schedule and focus rule in reach.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<OverrideRef>,
    #[serde(default)]
    pub level: ExceptionLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExceptionLevel {
    #[default]
    Allow,
    Warn,
}

impl ExceptionLevel {
    pub fn level(self) -> Level {
        match self {
            ExceptionLevel::Allow => Level::Allow,
            ExceptionLevel::Warn => Level::Warn,
        }
    }
}

/// Results another app reports, such as Anki's cards.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultsRef {
    /// The app, by the name it was approved under: `anki`.
    pub source: String,
    /// What it counts, in the plural: `cards`.
    pub unit: String,
}

/// `10m` of time, or `20` results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Amount {
    Results(u32),
    Time(#[serde(with = "duration_text::as_text")] Duration),
}

impl Amount {
    /// In the unit counters keep: milliseconds, or results.
    pub fn counted(self) -> u64 {
        match self {
            Amount::Results(n) => u64::from(n),
            Amount::Time(d) => u64::try_from(d.as_millis()).unwrap_or(u64::MAX),
        }
    }
}

/// Something useful gives time on a budget
/// ([ADR 0046](../../docs/adr/0046-earned-time-progress-api.md)): every
/// `every` of time on `targets`, or of `results`, raises the limit of
/// `budget` by `gives`, up to `at_most` in one window of that budget.
///
/// Its counter is a budget's; for results, it holds one millisecond for each.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarningSpec {
    /// The budget's bundle id. Without such a budget, nothing is earned.
    pub budget: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<TargetRef>,
    /// Instead of `targets`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub results: Option<ResultsRef>,
    pub every: Amount,
    #[serde(with = "duration_text::as_text")]
    pub gives: Duration,
    #[serde(with = "duration_text::as_text")]
    pub at_most: Duration,
}

/// The shortest `every`, `gives` and `at_most`.
const EARNING_MIN: Duration = Duration::from_secs(60);
/// The longest `at_most`: a week.
const EARNING_MAX: Duration = Duration::from_secs(7 * 24 * 3600);

impl EarningSpec {
    /// Time earned by what was counted in one window.
    pub fn earned(&self, counted: Duration) -> Duration {
        let times = counted.as_millis() / u128::from(self.every.counted().max(1));
        let ms = times.saturating_mul(self.gives.as_millis());
        self.at_most
            .min(Duration::from_millis(u64::try_from(ms).unwrap_or(u64::MAX)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleSpec {
    Budget(BudgetSpec),
    Schedule(ScheduleSpec),
    Focus(FocusSpec),
    Exception(ExceptionSpec),
    Earning(EarningSpec),
}

impl RuleSpec {
    pub fn kind(&self) -> RuleKind {
        match self {
            RuleSpec::Budget(_) => RuleKind::Budget,
            RuleSpec::Schedule(_) => RuleKind::Schedule,
            RuleSpec::Focus(_) => RuleKind::Focus,
            RuleSpec::Exception(_) => RuleKind::Exception,
            RuleSpec::Earning(_) => RuleKind::Earning,
        }
    }

    /// Every target reference in the spec (focus: the allowlist).
    pub fn target_refs(&self) -> &[TargetRef] {
        match self {
            RuleSpec::Budget(s) => &s.targets,
            RuleSpec::Schedule(s) => &s.targets,
            RuleSpec::Focus(s) => &s.allow_only,
            RuleSpec::Exception(s) => &s.targets,
            RuleSpec::Earning(s) => &s.targets,
        }
    }
}

pub const RULE_SCHEMA_VERSION: u32 = 1;

/// A rule as written in a bundle ([rules.md §9](../../docs/rules.md#9-ui-export-import-git-mode)).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "RawRule", into = "RawRule")]
pub struct RuleDef {
    /// Stable id within the scope (`social-daily`).
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub spec: RuleSpec,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default = "schema_v1")]
    schema_version: u32,
    /// Accepted for compatibility with server bundles; standalone rules
    /// always apply to the device user.
    #[serde(default, skip_serializing)]
    #[allow(dead_code)]
    subject: Option<serde_json::Value>,
    #[serde(rename = "type")]
    kind: RuleKind,
    spec: serde_json::Value,
}

fn schema_v1() -> u32 {
    RULE_SCHEMA_VERSION
}

impl TryFrom<RawRule> for RuleDef {
    type Error = String;

    fn try_from(r: RawRule) -> Result<Self, String> {
        if r.schema_version != RULE_SCHEMA_VERSION {
            return Err(format!(
                "rule {}: schema_version {} is not supported (this version reads {})",
                r.id, r.schema_version, RULE_SCHEMA_VERSION
            ));
        }
        let e = |err: serde_json::Error| format!("rule {}: spec: {err}", r.id);
        let spec = match r.kind {
            RuleKind::Budget => RuleSpec::Budget(serde_json::from_value(r.spec).map_err(e)?),
            RuleKind::Schedule => RuleSpec::Schedule(serde_json::from_value(r.spec).map_err(e)?),
            RuleKind::Focus => RuleSpec::Focus(serde_json::from_value(r.spec).map_err(e)?),
            RuleKind::Exception => RuleSpec::Exception(serde_json::from_value(r.spec).map_err(e)?),
            RuleKind::Earning => RuleSpec::Earning(serde_json::from_value(r.spec).map_err(e)?),
        };
        let def = RuleDef {
            id: r.id,
            name: r.name,
            enabled: r.enabled,
            spec,
        };
        def.validate()?;
        Ok(def)
    }
}

impl From<RuleDef> for RawRule {
    fn from(d: RuleDef) -> Self {
        let kind = d.spec.kind();
        let spec = match &d.spec {
            RuleSpec::Budget(s) => serde_json::to_value(s),
            RuleSpec::Schedule(s) => serde_json::to_value(s),
            RuleSpec::Focus(s) => serde_json::to_value(s),
            RuleSpec::Exception(s) => serde_json::to_value(s),
            RuleSpec::Earning(s) => serde_json::to_value(s),
        }
        .expect("rule specs always serialize");
        RawRule {
            id: d.id,
            name: d.name,
            enabled: d.enabled,
            schema_version: RULE_SCHEMA_VERSION,
            subject: None,
            kind,
            spec,
        }
    }
}

/// Lower-case letters, digits, `-` and `_`; 1 to 64 characters.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

impl RuleDef {
    /// Display name: `name`, or the id when empty.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let id = &self.id;
        if !valid_id(id) {
            return Err(format!(
                "rule id {id:?}: use 1-64 lower-case letters, digits, '-' or '_'"
            ));
        }
        let without = match &self.spec {
            RuleSpec::Focus(_) => true,
            RuleSpec::Earning(e) => e.results.is_some(),
            _ => false,
        };
        if self.spec.target_refs().is_empty() && !without {
            return Err(format!("rule {id}: needs at least one target"));
        }
        for t in self.spec.target_refs() {
            let empty = match t {
                TargetRef::Category(c) => c.0.is_empty(),
                TargetRef::App(a) => split_site(&normalize_app(a)).0.is_empty(),
                TargetRef::Domain(d) => split_site(&normalize_site(d)).0.is_empty(),
            };
            if empty {
                return Err(format!("rule {id}: empty target"));
            }
        }
        match &self.spec {
            RuleSpec::Budget(b) => {
                if b.levels.steps().is_empty() {
                    return Err(format!("rule {id}: escalation needs at least one step"));
                }
            }
            RuleSpec::Schedule(ScheduleSpec { when, level, .. })
            | RuleSpec::Focus(FocusSpec { when, level, .. }) => {
                if when.is_empty() {
                    return Err(format!("rule {id}: `when` needs at least one time range"));
                }
                if *level == Level::Allow {
                    return Err(format!("rule {id}: level `allow` would do nothing"));
                }
            }
            RuleSpec::Exception(_) => {}
            RuleSpec::Earning(e) => {
                if !valid_id(&e.budget) {
                    return Err(format!("rule {id}: `budget` needs the id of a budget rule"));
                }
                match (&e.results, e.every) {
                    (None, Amount::Time(_)) => {}
                    (Some(r), Amount::Results(n)) => {
                        if !e.targets.is_empty() {
                            return Err(format!(
                                "rule {id}: earns by `targets` or by `results`, not both"
                            ));
                        }
                        if !valid_id(&r.source) || r.unit.trim().is_empty() || n == 0 {
                            return Err(format!(
                                "rule {id}: `results` needs a source and a unit, and `every` at least 1"
                            ));
                        }
                    }
                    _ => {
                        return Err(format!(
                            "rule {id}: `every` is a time with `targets`, a number with `results`"
                        ));
                    }
                }
                let time = match e.every {
                    Amount::Time(d) => d,
                    Amount::Results(_) => EARNING_MIN,
                };
                if [time, e.gives, e.at_most].iter().any(|d| *d < EARNING_MIN) {
                    return Err(format!(
                        "rule {id}: `every`, `gives` and `at_most` are a minute or more"
                    ));
                }
                if e.at_most > EARNING_MAX {
                    return Err(format!("rule {id}: `at_most` is a week or less"));
                }
            }
        }
        Ok(())
    }
}

/// A rule with its lineage (stable identity across edits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub lineage: LineageId,
    pub def: RuleDef,
    /// Base rules this exception may override, when computed by the server
    /// from grants. `None` (standalone personal scope): every rule in the
    /// ruleset its `overrides` filter names.
    pub may_override: Option<BTreeSet<LineageId>>,
}

// ---- Evaluation -------------------------------------------------------------

/// What the core knows at evaluation time.
pub struct EvalContext<'a> {
    pub now: LocalDateTime,
    /// Scope default; budgets may override it.
    pub day_start: TimeOfDay,
    /// Time counted by a budget, or by an earning rule, in the budget's window
    /// that started on that local day.
    pub usage: &'a dyn Fn(LineageId, i32) -> Duration,
    /// Apps focus mode leaves alone (essentials, and browsers whose tabs an
    /// extension enforces by domain).
    pub focus_exempt: &'a dyn Fn(&Target) -> bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum OutcomeDetail {
    Budget {
        #[serde(with = "duration_text::as_text")]
        used: Duration,
        /// With what was earned.
        #[serde(with = "duration_text::as_text")]
        limit: Duration,
        /// The part of `limit` that earning rules added (ADR 0046).
        #[serde(
            with = "duration_text::as_text",
            skip_serializing_if = "Duration::is_zero"
        )]
        earned: Duration,
        /// Time left before the block, if the profile blocks.
        #[serde(with = "opt_duration_text")]
        left: Option<Duration>,
        /// Local time of the next reset.
        #[serde(skip)]
        resets_at: LocalDateTime,
        /// Seconds until the next reset.
        resets_in_secs: u64,
    },
    Schedule,
    Focus,
    Exception {
        priority: i32,
    },
}

mod opt_duration_text {
    use std::time::Duration;

    pub fn serialize<S: serde::Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(d) => s.serialize_str(&crate::duration_text::format(*d)),
            None => s.serialize_none(),
        }
    }
}

/// One rule's contribution to a decision.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RuleOutcome {
    #[serde(skip)]
    pub lineage: LineageId,
    pub rule: String,
    pub name: String,
    pub level: Level,
    pub detail: OutcomeDetail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    pub decision: Decision,
    /// Every applicable base rule and active exception, in ruleset order.
    pub outcomes: Vec<RuleOutcome>,
}

impl Evaluation {
    /// The outcomes behind the final level (base rules, then exceptions).
    pub fn because(&self) -> Vec<&RuleOutcome> {
        let pick = |ids: &[LineageId]| -> Vec<&RuleOutcome> {
            self.outcomes
                .iter()
                .filter(|o| ids.contains(&o.lineage))
                .collect()
        };
        let mut v = pick(&self.decision.because);
        v.extend(pick(&self.decision.exceptions));
        v
    }
}

/// Categories and rules one device enforces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ruleset {
    pub categories: Categories,
    pub rules: Vec<Rule>,
}

impl Ruleset {
    fn enabled(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|r| r.def.enabled)
    }

    /// Budget state for a rule now. `None` if the rule is not a budget.
    pub fn budget_status(&self, rule: &Rule, ctx: &EvalContext) -> Option<(Level, OutcomeDetail)> {
        let RuleSpec::Budget(b) = &rule.def.spec else {
            return None;
        };
        let day_start = b.day_start.unwrap_or(ctx.day_start);
        let window = b.window.start_day(&ctx.now, day_start);
        let used = (ctx.usage)(rule.lineage, window);
        let earned = self
            .earning_for(&rule.def.id)
            .map(|(r, e)| e.earned((ctx.usage)(r.lineage, window)))
            .fold(Duration::ZERO, Duration::saturating_add);
        let limit = b.limit.saturating_add(earned);
        let resets_at = b.window.reset_at(&ctx.now, day_start);
        let left = b.levels.block_at(limit).map(|at| at.saturating_sub(used));
        Some((
            b.levels.level(used, limit),
            OutcomeDetail::Budget {
                used,
                limit,
                earned,
                left,
                resets_at,
                resets_in_secs: ctx.now.secs_until(&resets_at),
            },
        ))
    }

    /// The enabled rules that earn time on the budget `id`.
    pub fn earning_for<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Iterator<Item = (&'a Rule, &'a EarningSpec)> + 'a {
        self.enabled().filter_map(move |r| match &r.def.spec {
            RuleSpec::Earning(e) if e.budget == id => Some((r, e)),
            _ => None,
        })
    }

    /// Start day of the window a rule counts time in now, to key its counter:
    /// a budget's own, or for an earning rule its budget's.
    pub fn count_window(&self, rule: &Rule, ctx: &EvalContext) -> Option<i32> {
        let b = match &rule.def.spec {
            RuleSpec::Budget(b) => b,
            RuleSpec::Earning(e) => self.enabled().find_map(|r| match &r.def.spec {
                RuleSpec::Budget(b) if r.def.id == e.budget => Some(b),
                _ => None,
            })?,
            _ => return None,
        };
        Some(
            b.window
                .start_day(&ctx.now, b.day_start.unwrap_or(ctx.day_start)),
        )
    }

    /// Budgets and earning rules that count time while `active` targets are
    /// in the foreground.
    pub fn counting_rules<'a>(
        &'a self,
        active: &'a [Target],
    ) -> impl Iterator<Item = &'a Rule> + 'a {
        self.enabled().filter(move |r| match &r.def.spec {
            RuleSpec::Budget(BudgetSpec { targets, .. })
            | RuleSpec::Earning(EarningSpec { targets, .. }) => active
                .iter()
                .any(|t| any_matches(targets, t, &self.categories)),
            _ => false,
        })
    }

    fn may_override(&self, exception: &Rule, base: &Rule) -> bool {
        let RuleSpec::Exception(e) = &exception.def.spec else {
            return false;
        };
        let in_filter = e.overrides.is_empty()
            || e.overrides.iter().any(|o| match o {
                OverrideRef::Kind(k) => *k == base.def.spec.kind(),
                OverrideRef::Rule { rule } => *rule == base.def.id,
            });
        in_filter
            && exception
                .may_override
                .as_ref()
                .is_none_or(|s| s.contains(&base.lineage))
    }

    /// Decision for one target now (bypass is the caller's business).
    pub fn evaluate(&self, target: &Target, ctx: &EvalContext) -> Evaluation {
        let cats = &self.categories;
        let mut outcomes = Vec::new();
        let mut base = Vec::new();
        let mut base_rules = Vec::new();
        let mut active_exceptions = Vec::new();

        for rule in self.enabled() {
            let applies = match &rule.def.spec {
                RuleSpec::Budget(b) => any_matches(&b.targets, target, cats)
                    .then(|| self.budget_status(rule, ctx))
                    .flatten(),
                RuleSpec::Schedule(s) => (any_matches(&s.targets, target, cats)
                    && any_contains(&s.when, &ctx.now))
                .then(|| (s.level.clone(), OutcomeDetail::Schedule)),
                RuleSpec::Focus(f) => (any_contains(&f.when, &ctx.now)
                    && !any_matches(&f.allow_only, target, cats)
                    && !(ctx.focus_exempt)(target))
                .then(|| (f.level.clone(), OutcomeDetail::Focus)),
                RuleSpec::Exception(e) => (any_matches(&e.targets, target, cats)
                    && (e.when.is_empty() || any_contains(&e.when, &ctx.now)))
                .then(|| {
                    (
                        e.level.level(),
                        OutcomeDetail::Exception {
                            priority: e.priority,
                        },
                    )
                }),
                // Seen in the limit of its budget.
                RuleSpec::Earning(_) => None,
            };
            let Some((level, detail)) = applies else {
                continue;
            };
            if rule.def.spec.kind() == RuleKind::Exception {
                active_exceptions.push(rule);
            } else {
                base.push(BaseOutcome {
                    rule: rule.lineage,
                    level: level.clone(),
                });
                base_rules.push(rule);
            }
            outcomes.push(RuleOutcome {
                lineage: rule.lineage,
                rule: rule.def.id.clone(),
                name: rule.def.label().to_owned(),
                level,
                detail,
            });
        }

        let exceptions: Vec<ExceptionOutcome> = active_exceptions
            .iter()
            .map(|e| {
                let RuleSpec::Exception(spec) = &e.def.spec else {
                    unreachable!("filtered above")
                };
                ExceptionOutcome {
                    rule: e.lineage,
                    priority: spec.priority,
                    level: spec.level.level(),
                    may_override: base_rules
                        .iter()
                        .filter(|b| self.may_override(e, b))
                        .map(|b| b.lineage)
                        .collect(),
                }
            })
            .collect();

        Evaluation {
            decision: resolve(&base, &exceptions),
            outcomes,
        }
    }

    /// Level for targets no rule names: the strictest active focus level,
    /// else `Allow`. Focus-exempt targets must be listed explicitly.
    pub fn default_level(&self, ctx: &EvalContext) -> Level {
        let levels: Vec<Level> = self
            .enabled()
            .filter_map(|r| match &r.def.spec {
                RuleSpec::Focus(f) if any_contains(&f.when, &ctx.now) => Some(f.level.clone()),
                _ => None,
            })
            .collect();
        strictest(&levels)
    }

    /// Every concrete target named by an enabled rule.
    pub fn named_targets(&self) -> BTreeSet<Target> {
        self.enabled()
            .flat_map(|r| r.def.spec.target_refs())
            .flat_map(|t| t.expand(&self.categories))
            .collect()
    }
}

#[cfg(test)]
mod tests;
