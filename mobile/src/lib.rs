//! The core embedded in the Android app (and later iOS) through UniFFI
//! ([ADR 0033](../../docs/adr/0033-android-app.md)).
//!
//! The surface is deliberately tiny: `call` takes the same methods and JSON
//! parameters as the desktop daemon's socket ([`clockblock_core::api`]), so
//! every front end speaks one language and new methods need no new bindings.
//! Events (`state.changed`, `notice`, `rules.changed`) go to a listener.
//!
//! The `sync.*` methods that reach a server ([`clockblock_core::sync`])
//! block on the network for up to a minute: call them off the main thread,
//! and keep the 1 s tick on another one (they hold no lock meanwhile).

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::TimeZone;
use clockblock_core::api::{self, Event};
use clockblock_core::engine::{Engine, EngineConfig};
use clockblock_model::time::{Clock, SystemClock, UnixMillis};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    /// `code` as in `clockblock_core::api::codes` (1 = refused, 2 = not
    /// found). Not named `message`: that clashes with Kotlin's exceptions.
    #[error("{reason}")]
    Failed { code: i64, reason: String },
}

impl From<api::ApiError> for CoreError {
    fn from(e: api::ApiError) -> Self {
        CoreError::Failed {
            code: e.code,
            reason: e.message,
        }
    }
}

/// Receives events, on the thread that caused them, after the core is
/// unlocked (so the listener may call back into the core).
#[uniffi::export(with_foreign)]
pub trait CoreListener: Send + Sync {
    fn on_event(&self, method: String, params_json: String);
}

#[derive(uniffi::Object)]
pub struct Core {
    engine: Mutex<Engine>,
    listener: Mutex<Option<Arc<dyn CoreListener>>>,
}

fn local_offset(ms: UnixMillis) -> i32 {
    chrono::Local
        .timestamp_millis_opt(ms.0)
        .single()
        .map(|d| d.offset().local_minus_utc())
        .unwrap_or(0)
}

#[uniffi::export]
impl Core {
    /// Opens (or creates) the database. `essentials`: app ids focus mode
    /// never blocks (this app, the launcher, system UI, the dialer…).
    #[uniffi::constructor]
    pub fn open(db_path: String, essentials: Vec<String>) -> Result<Arc<Self>, CoreError> {
        let config = EngineConfig {
            essentials,
            ..EngineConfig::default()
        };
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let engine = Engine::open_path(Path::new(&db_path), clock, Box::new(local_offset), config)
            .map_err(api::ApiError::from)?;
        Ok(Arc::new(Core {
            engine: Mutex::new(engine),
            listener: Mutex::new(None),
        }))
    }

    pub fn set_listener(&self, listener: Option<Arc<dyn CoreListener>>) {
        *self.listener.lock().unwrap_or_else(|p| p.into_inner()) = listener;
    }

    /// Runs a method (see `clockblock_core::api::call`); returns its result
    /// as JSON.
    pub fn call(&self, method: String, params_json: String) -> Result<String, CoreError> {
        let params: serde_json::Value = if params_json.trim().is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(&params_json).map_err(|e| CoreError::Failed {
                code: api::codes::PARSE_ERROR,
                reason: e.to_string(),
            })?
        };
        let reply = match clockblock_core::sync::call(&self.engine, &method, &params) {
            Some(r) => r?,
            None => api::call(&mut self.engine(), &method, &params)?,
        };
        self.emit(reply.events);
        Ok(reply.result.to_string())
    }

    /// Advances time; call about once a second.
    pub fn tick(&self) -> Result<(), CoreError> {
        let events = api::tick(&mut self.engine())?;
        self.emit(events);
        Ok(())
    }

    /// Writes counters to disk (before the process may be killed).
    pub fn flush(&self) -> Result<(), CoreError> {
        self.engine()
            .flush()
            .map_err(|e| CoreError::from(api::ApiError::from(e)))
    }
}

impl Core {
    fn engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn emit(&self, events: Vec<Event>) {
        if events.is_empty() {
            return;
        }
        let listener = self
            .listener
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(l) = listener {
            for e in events {
                l.on_event(e.method.to_owned(), e.params.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<String>>);

    impl CoreListener for Recorder {
        fn on_event(&self, method: String, _params_json: String) {
            self.0.lock().unwrap().push(method);
        }
    }

    #[test]
    fn calls_and_events() {
        let dir = std::env::temp_dir().join(format!("cb-mobile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("core.sqlite");
        let _ = std::fs::remove_file(&db);
        let core = Core::open(
            db.to_string_lossy().into(),
            vec!["org.clockblock.android".into()],
        )
        .unwrap();
        let rec = Arc::new(Recorder::default());
        core.set_listener(Some(rec.clone()));

        let bundle = json!({
            "format": "clockblock.bundle/v1",
            "rules": [{ "id": "yt", "type": "schedule",
                        "spec": { "targets": [{ "app": "com.google.android.youtube" }],
                                  "when": [{ "start": "00:00", "end": "00:00" }] } }]
        });
        let r: Value = serde_json::from_str(
            &core
                .call(
                    "bundle.apply".into(),
                    json!({ "bundle": bundle }).to_string(),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(r["applied"].as_array().unwrap().len(), 1);
        assert_eq!(*rec.0.lock().unwrap(), ["state.changed", "rules.changed"]);

        let level: Value = serde_json::from_str(
            &core
                .call(
                    "state.level".into(),
                    json!({ "target": { "kind": "app", "platform_id": "com.google.android.youtube" } }).to_string(),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(level["level"], "block");

        rec.0.lock().unwrap().clear();
        let calc = json!({ "kind": "app", "platform_id": "com.android.calculator2" });
        let test: Value = serde_json::from_str(
            &core
                .call(
                    "test.start".into(),
                    json!({ "targets": [calc], "duration": "1m" }).to_string(),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(test["left_secs"], 60);
        assert_eq!(*rec.0.lock().unwrap(), ["state.changed"]);
        let level: Value = serde_json::from_str(
            &core
                .call("state.level".into(), json!({ "target": calc }).to_string())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(level["level"], "block");
        let ended: Value =
            serde_json::from_str(&core.call("test.end".into(), "{}".into()).unwrap()).unwrap();
        assert_eq!(ended["ended"], true);

        let err = core
            .call("bypass.start".into(), r#"{"reason":"short"}"#.into())
            .unwrap_err();
        assert!(matches!(err, CoreError::Failed { code: 1, .. }));
        assert!(core.call("nope".into(), String::new()).is_err());
        core.tick().unwrap();
        core.flush().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
