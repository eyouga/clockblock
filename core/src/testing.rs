//! In-memory fakes for core tests (AGENTS.md §5). Only compiled for tests or
//! with the `testing` feature.

use std::sync::Mutex;

use async_trait::async_trait;
use clockblock_model::level::Level;

use crate::ports::*;

/// Fake enforcer implementing the [`Enforcer`] contract: idempotent, ignores
/// stale `(epoch, version)`, reports what it cannot enforce (also when the same
/// state is applied again).
pub struct FakeEnforcer {
    caps: EnforcerCapabilities,
    applied: Mutex<Option<(DesiredState, ReconcileReport)>>,
}

impl FakeEnforcer {
    pub fn new(caps: EnforcerCapabilities) -> Self {
        Self {
            caps,
            applied: Mutex::new(None),
        }
    }

    /// Level the fake currently applies to a target.
    pub fn level_of(&self, target: &Target) -> Level {
        let guard = self.applied.lock().expect("poisoned");
        let Some((state, _)) = guard.as_ref() else {
            return Level::Allow;
        };
        if let Some(b) = &state.bypass {
            if b.targets.as_ref().is_none_or(|ts| ts.contains(target)) {
                return Level::Allow;
            }
        }
        state
            .entries
            .iter()
            .find(|(t, _)| t == target)
            .map(|(_, l)| l.clone())
            .unwrap_or(Level::Allow)
    }

    fn supports(&self, target: &Target, level: &Level) -> std::result::Result<(), String> {
        let target_ok = match target {
            Target::App { .. } => self.caps.apps,
            Target::Domain { .. } => self.caps.domains,
        };
        if !target_ok {
            return Err("target kind not supported".into());
        }
        let level_ok = match level {
            Level::Allow => true,
            Level::Warn => self.caps.warn,
            Level::Friction(_) => self.caps.friction,
            Level::Block => self.caps.block,
        };
        if !level_ok {
            return Err("level not supported".into());
        }
        Ok(())
    }
}

#[async_trait]
impl Enforcer for FakeEnforcer {
    fn capabilities(&self) -> EnforcerCapabilities {
        self.caps
    }

    async fn reconcile(&self, state: &DesiredState) -> crate::ports::Result<ReconcileReport> {
        let mut applied = self.applied.lock().expect("poisoned");
        if let Some((cur, report)) = applied.as_ref() {
            if state.epoch == cur.epoch && state.version <= cur.version {
                return Ok(report.clone());
            }
        }
        let mut kept = Vec::new();
        let mut unenforced = Vec::new();
        for (t, l) in &state.entries {
            match self.supports(t, l) {
                Ok(()) => kept.push((t.clone(), l.clone())),
                Err(reason) => unenforced.push((t.clone(), l.clone(), reason)),
            }
        }
        let report = ReconcileReport {
            applied_version: state.version,
            unenforced,
        };
        let new_state = DesiredState {
            epoch: state.epoch,
            version: state.version,
            entries: kept,
            bypass: state.bypass.clone(),
        };
        *applied = Some((new_state, report.clone()));
        Ok(report)
    }

    async fn health(&self) -> Health {
        Health::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> Target {
        Target::App {
            platform_id: id.into(),
        }
    }

    fn caps() -> EnforcerCapabilities {
        EnforcerCapabilities {
            apps: true,
            domains: false,
            warn: true,
            friction: false,
            block: true,
            strength: Strength::UserKillable,
        }
    }

    fn state(epoch: u64, version: u64, entries: Vec<(Target, Level)>) -> DesiredState {
        DesiredState {
            epoch,
            version,
            entries,
            bypass: None,
        }
    }

    #[tokio::test]
    async fn contract() {
        let e = FakeEnforcer::new(caps());
        let s1 = state(
            1,
            2,
            vec![
                (app("steam"), Level::Block),
                (
                    Target::Domain {
                        host: "youtube.com".into(),
                    },
                    Level::Block,
                ),
            ],
        );
        let r = e.reconcile(&s1).await.unwrap();
        assert_eq!(r.applied_version, 2);
        assert_eq!(
            r.unenforced.len(),
            1,
            "domain must be reported, not dropped"
        );
        assert_eq!(e.level_of(&app("steam")), Level::Block);

        // Idempotent, and the report is not lost on reapply.
        assert_eq!(e.reconcile(&s1).await.unwrap(), r);

        // Stale version ignored.
        e.reconcile(&state(1, 1, vec![])).await.unwrap();
        assert_eq!(e.level_of(&app("steam")), Level::Block);

        // A new epoch (core reinstalled, counter restarted) is applied.
        e.reconcile(&state(2, 1, vec![])).await.unwrap();
        assert_eq!(e.level_of(&app("steam")), Level::Allow);
    }

    #[test]
    fn wire_names() {
        let json = |v: &dyn erased::Ser| v.to_json();
        assert_eq!(json(&PushKind::UnifiedPush), "\"unifiedpush\"");
        assert_eq!(json(&Level::Block), "\"block\"");
        assert_eq!(
            json(&Health::Degraded("x".into())),
            r#"{"status":"degraded","reason":"x"}"#
        );
    }

    mod erased {
        pub trait Ser {
            fn to_json(&self) -> String;
        }
        impl<T: serde::Serialize> Ser for T {
            fn to_json(&self) -> String {
                serde_json::to_string(self).unwrap()
            }
        }
    }
}
