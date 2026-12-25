//! Is this server set up right? What `clockblock-server check` prints, and
//! what `serve` logs when it starts
//! ([server.md §6](../../docs/server.md#6-operations),
//! [ADR 0041](../../docs/adr/0041-web-sign-in-and-hardening.md)).

use std::sync::Arc;

use clockblock_model::time::UnixMillis;

use crate::auth::oidc::Provider;
use crate::config::{Config, encrypted_or_local};
use crate::db::{DbError, Pool, migrate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    /// Works, but probably not as meant.
    Warning,
    /// Doesn't work.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub level: Level,
    pub about: &'static str,
    pub message: String,
}

impl Finding {
    fn new(level: Level, about: &'static str, message: impl Into<String>) -> Self {
        Self {
            level,
            about,
            message: message.into(),
        }
    }

    pub fn log(&self) {
        let (about, message) = (self.about, self.message.as_str());
        match self.level {
            Level::Ok => tracing::info!("{about}: {message}"),
            Level::Warning => tracing::warn!("{about}: {message}"),
            Level::Broken => tracing::error!("{about}: {message}"),
        }
    }
}

/// What the settings alone tell. They were parsed, so nothing is broken.
pub fn settings(config: &Config) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut add = |level, about, message: String| found.push(Finding::new(level, about, message));
    match &config.public_url {
        None => add(
            Level::Warning,
            "public_url",
            "not set: people can't sign in, and devices rely on the address they enrolled with"
                .into(),
        ),
        Some(url) if !encrypted_or_local(url) => add(
            Level::Warning,
            "public_url",
            format!("{url} is not https://: device tokens and rules travel in the clear"),
        ),
        Some(url) => add(Level::Ok, "public_url", url.clone()),
    }
    if !config.listen.ip().is_loopback() && config.trusted_proxies.is_empty() {
        add(
            Level::Warning,
            "trusted_proxies",
            "empty: behind a reverse proxy, everyone shares one count of tries".into(),
        );
    }
    if config.dev_mode {
        add(
            Level::Warning,
            "dev_mode",
            "on: devices in dev mode skip every waiting period".into(),
        );
    }
    match &config.oidc {
        None => add(
            Level::Warning,
            "oidc",
            "not set: nobody can sign in, only an operator can issue device codes".into(),
        ),
        Some(oidc) if oidc.admin_claim.is_none() => add(
            Level::Warning,
            "oidc.admin_claim",
            "not set: nobody will be an admin".into(),
        ),
        Some(_) => {}
    }
    found
}

pub async fn database(pool: &Pool) -> Finding {
    let look = async {
        let db = pool.get().await?;
        let version: String = db.query_one("SHOW server_version", &[]).await?.get(0);
        Ok::<_, DbError>((version, migrate::status(&db).await?))
    };
    let (version, status) = match look.await {
        Ok(found) => found,
        Err(e) => {
            let why = whole(&e);
            let why = why.strip_prefix("database: ").unwrap_or(&why);
            return Finding::new(Level::Broken, "database", why);
        }
    };
    if let Some(why) = status.blocker() {
        return Finding::new(Level::Broken, "database", why);
    }
    if !status.is_current() {
        let n = status.pending.len();
        return Finding::new(
            Level::Warning,
            "database",
            format!(
                "PostgreSQL {version}, {n} migrations to apply: `migrate` or `serve --migrate`"
            ),
        );
    }
    Finding::new(
        Level::Ok,
        "database",
        format!("PostgreSQL {version}, schema current"),
    )
}

/// "database: error connecting to server" says little without its cause.
fn whole(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        if !text.contains(&c.to_string()) {
            text = format!("{text}: {c}");
        }
        cause = c.source();
    }
    text
}

pub async fn provider(provider: &Arc<Provider>, now: UnixMillis) -> Vec<Finding> {
    match provider.problems(now).await {
        Err(e) => vec![Finding::new(Level::Broken, "oidc", e.to_string())],
        Ok(problems) => {
            let mut found: Vec<Finding> = problems
                .into_iter()
                .map(|p| Finding::new(Level::Warning, "oidc", p))
                .collect();
            found.push(Finding::new(
                Level::Ok,
                "oidc",
                format!(
                    "{} answers; register this redirect address there: {}",
                    provider.name(),
                    provider.redirect_uri()
                ),
            ));
            found
        }
    }
}

#[cfg(test)]
mod tests;
