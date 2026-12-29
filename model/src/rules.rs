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
use uuid::Uuid;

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

/// How much of something: `30m` of time, or `10 videos`
/// ([ADR 0047](../../docs/adr/0047-budgets-by-number-of-videos.md)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(into = "String", try_from = "RawMeasure")]
pub enum Measure {
    Time(Duration),
    Videos(u32),
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum RawMeasure {
    Secs(u64),
    Text(String),
}

impl TryFrom<RawMeasure> for Measure {
    type Error = String;

    fn try_from(r: RawMeasure) -> Result<Self, String> {
        let t = match r {
            RawMeasure::Secs(n) => return Ok(Measure::Time(Duration::from_secs(n))),
            RawMeasure::Text(t) => t,
        };
        let number = t
            .trim()
            .strip_suffix("videos")
            .or_else(|| t.trim().strip_suffix("video"));
        match number {
            Some(n) => n
                .trim()
                .parse()
                .map(Measure::Videos)
                .map_err(|_| format!("not a number of videos: {t:?}")),
            None => duration_text::parse(&t).map(Measure::Time),
        }
    }
}

impl From<Measure> for String {
    fn from(m: Measure) -> String {
        match m {
            Measure::Time(d) => duration_text::format(d),
            Measure::Videos(1) => "1 video".into(),
            Measure::Videos(n) => format!("{n} videos"),
        }
    }
}

impl Measure {
    /// In what counters keep: time, or a millisecond for each video.
    pub fn counted(self) -> Duration {
        match self {
            Measure::Time(d) => d,
            Measure::Videos(n) => Duration::from_millis(u64::from(n)),
        }
    }

    /// The same kind of thing, from a counter.
    fn like(self, counted: Duration) -> Measure {
        match self {
            Measure::Time(_) => Measure::Time(counted),
            Measure::Videos(_) => {
                Measure::Videos(u32::try_from(counted.as_millis()).unwrap_or(u32::MAX))
            }
        }
    }

    pub fn videos(self) -> Option<u32> {
        match self {
            Measure::Time(_) => None,
            Measure::Videos(n) => Some(n),
        }
    }

    pub fn time(self) -> Option<Duration> {
        match self {
            Measure::Time(d) => Some(d),
            Measure::Videos(_) => None,
        }
    }

    /// Whether this is at most `other`; never across kinds.
    pub fn within(self, other: Measure) -> bool {
        self.videos().is_some() == other.videos().is_some() && self.counted() <= other.counted()
    }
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

    /// Usage from which a step applies. The last video allowed is watched to
    /// its end: a step on videos applies from the next one on, and has no
    /// `plus`.
    pub fn threshold(s: &EscalationStep, limit: Measure) -> Duration {
        let limit = match limit {
            Measure::Time(d) => d,
            Measure::Videos(n) => {
                let done = (u64::from(n) * u64::from(s.percent)).div_ceil(100);
                return Duration::from_millis(done + 1);
            }
        };
        let pct = limit.as_millis() * u128::from(s.percent) / 100;
        Duration::from_millis(pct.min(u128::from(u64::MAX)) as u64) + s.plus
    }

    /// Level for `used` out of `limit`: the strictest step reached.
    pub fn level(&self, used: Duration, limit: Measure) -> Level {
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
    pub fn block_at(&self, limit: Measure) -> Option<Duration> {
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
    pub limit: Measure,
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
    /// What is left over when the window ends stays for the next ones, up to
    /// this much ([ADR 0053](../../docs/adr/0053-kept-time.md)). Without it,
    /// earned time ends with the window.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "duration_text::as_text_if_any"
    )]
    pub keep: Option<Duration>,
}

const HOUR: Duration = Duration::from_secs(3600);
/// The shortest `every`, `gives`, `at_most` and `keep`.
const EARNING_MIN: Duration = Duration::from_secs(60);
/// The longest `at_most` and `keep`: a week.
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
                for s in b.levels.steps().iter() {
                    s.level.validate().map_err(|e| format!("rule {id}: {e}"))?;
                }
                match b.limit {
                    Measure::Time(_) if b.window == Window::Visit => {
                        return Err(format!(
                            "rule {id}: `window: visit` counts videos, not time"
                        ));
                    }
                    Measure::Time(d) if b.window == Window::Hour && d >= HOUR => {
                        return Err(format!(
                            "rule {id}: `window: hour` needs a limit under an hour"
                        ));
                    }
                    Measure::Videos(0) => {
                        return Err(format!(
                            "rule {id}: at least 1 video; a schedule blocks them all"
                        ));
                    }
                    Measure::Videos(_) if has_plus(&b.levels) => {
                        return Err(format!("rule {id}: `plus` is a time, this counts videos"));
                    }
                    _ => {}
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
                level.validate().map_err(|e| format!("rule {id}: {e}"))?;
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
                let keep = e.keep.unwrap_or(EARNING_MIN);
                if [time, e.gives, e.at_most, keep]
                    .iter()
                    .any(|d| *d < EARNING_MIN)
                {
                    return Err(format!(
                        "rule {id}: `every`, `gives`, `at_most` and `keep` are a minute or more"
                    ));
                }
                if e.at_most.max(keep) > EARNING_MAX {
                    return Err(format!(
                        "rule {id}: `at_most` and `keep` are a week or less"
                    ));
                }
            }
        }
        Ok(())
    }
}

fn has_plus(e: &Escalation) -> bool {
    matches!(e, Escalation::Steps(s) if s.iter().any(|s| !s.plus.is_zero()))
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

impl RuleSpec {
    /// What the rule counts, if not time.
    fn unit(&self) -> Option<String> {
        match self {
            RuleSpec::Budget(b) => b.limit.videos().map(|_| "videos".to_owned()),
            RuleSpec::Earning(e) => e
                .results
                .as_ref()
                .map(|r| format!("{}/{}", r.source, r.unit.trim().to_lowercase())),
            _ => None,
        }
    }

    /// The id of the rule's counters. A rule that counts time uses its
    /// lineage; one that counts something else an id of its own, made from
    /// both, so that minutes are never read as videos when it changes.
    pub fn counter(&self, lineage: LineageId) -> LineageId {
        match self.unit() {
            None => lineage,
            Some(u) => LineageId(Uuid::new_v5(&lineage.0, u.as_bytes())),
        }
    }
}

impl Rule {
    pub fn counter(&self) -> LineageId {
        self.def.spec.counter(self.lineage)
    }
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

/// An earning rule in the open window of its budget ([`Ruleset::earnings`]).
#[derive(Debug, Clone)]
pub struct Earned<'a> {
    pub rule: &'a Rule,
    pub spec: &'a EarningSpec,
    /// Its counter: time, or a millisecond for each result.
    pub counted: Duration,
    /// Earned in this window.
    pub earned: Duration,
    /// Left over from earlier windows.
    pub kept: Duration,
    /// What stays for the next window if nothing more happens in this one.
    pub later: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum OutcomeDetail {
    Budget {
        used: Measure,
        /// With what was earned.
        limit: Measure,
        window: Window,
        /// The part of `limit` that earning rules added (ADR 0046), in this
        /// window or kept from earlier ones.
        #[serde(
            with = "duration_text::as_text",
            skip_serializing_if = "Duration::is_zero"
        )]
        earned: Duration,
        /// What is left before the block, if the profile blocks.
        left: Option<Measure>,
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
        let window = b.window.start(&ctx.now, day_start);
        let used = (ctx.usage)(rule.counter(), window);
        let earned = self
            .earnings(rule, ctx)
            .iter()
            .map(|e| e.earned.saturating_add(e.kept))
            .fold(Duration::ZERO, Duration::saturating_add);
        let limit = b.limit.like(b.limit.counted().saturating_add(earned));
        let resets_at = b.window.reset_at(&ctx.now, day_start);
        let left = b.levels.block_at(limit).map(|at| match limit {
            Measure::Time(_) => at.saturating_sub(used),
            // Not counting the one that is blocked.
            Measure::Videos(_) => at.saturating_sub(used + Duration::from_millis(1)),
        });
        Some((
            b.levels.level(used, limit),
            OutcomeDetail::Budget {
                // One video more was opened, and blocked.
                used: limit.like(match limit {
                    Measure::Time(_) => used,
                    Measure::Videos(_) => used.min(limit.counted()),
                }),
                limit,
                window: b.window,
                earned,
                left: left.map(|l| limit.like(l)),
                resets_at,
                resets_in_secs: ctx.now.secs_until(&resets_at),
            },
        ))
    }

    /// The enabled budget `id`, if it is one of time.
    fn time_budget(&self, id: &str) -> Option<&BudgetSpec> {
        self.enabled().find_map(|r| match &r.def.spec {
            RuleSpec::Budget(b) if r.def.id == id && b.limit.videos().is_none() => Some(b),
            _ => None,
        })
    }

    /// The enabled rules that earn time on the budget `id`.
    pub fn earning_for<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Iterator<Item = (&'a Rule, &'a EarningSpec)> + 'a {
        let timed = self.time_budget(id).is_some();
        self.enabled().filter_map(move |r| match &r.def.spec {
            RuleSpec::Earning(e) if timed && e.budget == id => Some((r, e)),
            _ => None,
        })
    }

    /// What each earning rule adds to the budget `rule` now.
    ///
    /// Kept time isn't stored anywhere: it follows from the counters of the
    /// windows before, so every device finds the same, also when another one
    /// tells later what it counted.
    pub fn earnings<'a>(&'a self, rule: &'a Rule, ctx: &EvalContext) -> Vec<Earned<'a>> {
        let RuleSpec::Budget(b) = &rule.def.spec else {
            return Vec::new();
        };
        let rules: Vec<(&Rule, &EarningSpec)> = self.earning_for(&rule.def.id).collect();
        let window = b
            .window
            .start(&ctx.now, b.day_start.unwrap_or(ctx.day_start));
        // What is left at the end of a window that began with `kept`. The
        // budget's own time is used first, then what ends with the window.
        let left_over = |window: i32, kept: &[Duration]| -> Vec<Duration> {
            let used = (ctx.usage)(rule.counter(), window);
            let mut over = used.saturating_sub(b.limit.counted());
            let mut left: Vec<Duration> = rules
                .iter()
                .zip(kept)
                .map(|((r, e), k)| {
                    e.earned((ctx.usage)(r.counter(), window))
                        .saturating_add(*k)
                })
                .collect();
            for keeps in [false, true] {
                for (l, _) in left
                    .iter_mut()
                    .zip(&rules)
                    .filter(|(_, (_, e))| e.keep.is_some() == keeps)
                {
                    let part = over.min(*l);
                    over -= part;
                    *l -= part;
                }
            }
            left.iter()
                .zip(&rules)
                .map(|(l, (_, e))| e.keep.unwrap_or_default().min(*l))
                .collect()
        };
        let mut kept = vec![Duration::ZERO; rules.len()];
        let keeps = rules.iter().any(|(_, e)| e.keep.is_some());
        for w in b.window.earlier(window).filter(|_| keeps) {
            kept = left_over(w, &kept);
        }
        let later = left_over(window, &kept);
        rules
            .iter()
            .zip(kept.into_iter().zip(later))
            .map(|((r, e), (kept, later))| {
                let counted = (ctx.usage)(r.counter(), window);
                Earned {
                    rule: r,
                    spec: e,
                    counted,
                    earned: e.earned(counted),
                    kept,
                    later,
                }
            })
            .collect()
    }

    /// The window a rule counts time in now ([`Window::start`]), to key its counter:
    /// a budget's own, or for an earning rule its budget's.
    pub fn count_window(&self, rule: &Rule, ctx: &EvalContext) -> Option<i32> {
        let b = match &rule.def.spec {
            RuleSpec::Budget(b) => b,
            RuleSpec::Earning(e) => self.time_budget(&e.budget)?,
            _ => return None,
        };
        Some(
            b.window
                .start(&ctx.now, b.day_start.unwrap_or(ctx.day_start)),
        )
    }

    /// Budgets and earning rules that count while `active` targets are in
    /// the foreground: time, or the videos in them.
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

    /// Budgets that count the videos of `target`.
    pub fn counting_videos<'a>(&'a self, target: &'a Target) -> impl Iterator<Item = &'a Rule> {
        self.enabled().filter(move |r| match &r.def.spec {
            RuleSpec::Budget(b) => {
                b.limit.videos().is_some() && any_matches(&b.targets, target, &self.categories)
            }
            _ => false,
        })
    }

    /// The apps, without section, whose videos a budget counts.
    pub fn video_apps(&self) -> BTreeSet<String> {
        self.enabled()
            .filter_map(|r| match &r.def.spec {
                RuleSpec::Budget(b) if b.limit.videos().is_some() => Some(&b.targets),
                _ => None,
            })
            .flatten()
            .flat_map(|t| t.expand(&self.categories))
            .filter_map(|t| match t {
                Target::App { platform_id } => Some(split_site(&platform_id).0.to_owned()),
                Target::Domain { .. } => None,
            })
            .collect()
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
