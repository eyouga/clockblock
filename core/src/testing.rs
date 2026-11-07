//! In-memory fakes for core tests (AGENTS.md §5).

use std::sync::Mutex;

use async_trait::async_trait;
use clockblock_model::level::Level;

use crate::ports::*;

/// Fake enforcer that records the applied state and implements the
/// [`Enforcer`] contract: idempotent, ignores stale versions, reports what it
/// cannot enforce.
pub struct FakeEnforcer {
    caps: EnforcerCapabilities,
    applied: Mutex<Option<DesiredState>>,
}

impl FakeEnforcer {
    pub fn new(caps: EnforcerCapabilities) -> Self {
        Self {
            caps,
            applied: Mutex::new(None),
        }
    }

    /// Effective level the fake currently applies to a target.
    pub fn level_of(&self, target: &Target) -> Level {
        let guard = self.applied.lock().expect("poisoned");
        let Some(state) = guard.as_ref() else {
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
        if let Some(cur) = applied.as_ref() {
            if state.version <= cur.version {
                return Ok(ReconcileReport {
                    applied_version: cur.version,
                    unenforced: Vec::new(),
                });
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
        *applied = Some(DesiredState {
            version: state.version,
            entries: kept,
            bypass: state.bypass.clone(),
        });
        Ok(ReconcileReport {
            applied_version: state.version,
            unenforced,
        })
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

    #[tokio::test]
    async fn contract() {
        let e = FakeEnforcer::new(caps());
        let s1 = DesiredState {
            version: 2,
            entries: vec![
                (app("steam"), Level::Block),
                (
                    Target::Domain {
                        host: "youtube.com".into(),
                    },
                    Level::Block,
                ),
            ],
            bypass: None,
        };
        let r = e.reconcile(&s1).await.unwrap();
        assert_eq!(r.applied_version, 2);
        assert_eq!(
            r.unenforced.len(),
            1,
            "domain must be reported, not silently dropped"
        );
        assert_eq!(e.level_of(&app("steam")), Level::Block);

        // Idempotent.
        assert_eq!(e.reconcile(&s1).await.unwrap().applied_version, 2);

        // Stale state ignored.
        let stale = DesiredState {
            version: 1,
            entries: vec![],
            bypass: None,
        };
        assert_eq!(e.reconcile(&stale).await.unwrap().applied_version, 2);
        assert_eq!(e.level_of(&app("steam")), Level::Block);
    }
}
