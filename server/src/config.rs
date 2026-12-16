//! Deployment settings: an optional `clockblock.toml`, then `CLOCKBLOCK_*`
//! environment variables, which win
//! ([server.md §5](../../docs/server.md#5-configuration)). Everything
//! user-facing (rules, circles, defaults) lives in the database instead.

use std::fmt;
use std::net::SocketAddr;
use std::path::Path;

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8080";
pub const DEFAULT_MAX_CONNECTIONS: usize = 10;

/// The environment variables read, in the order they are applied.
pub const ENV_LISTEN: &str = "CLOCKBLOCK_LISTEN";
pub const ENV_PUBLIC_URL: &str = "CLOCKBLOCK_PUBLIC_URL";
pub const ENV_DATABASE_URL: &str = "CLOCKBLOCK_DATABASE_URL";
pub const ENV_DATABASE_MAX_CONNECTIONS: &str = "CLOCKBLOCK_DATABASE_MAX_CONNECTIONS";
pub const ENV_DEV_MODE: &str = "CLOCKBLOCK_DEV_MODE";

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Address and port to listen on. A reverse proxy in front terminates
    /// TLS ([protocol.md §1](../../docs/protocol.md#1-transport)).
    pub listen: SocketAddr,
    /// The address people and devices reach the server at, through the
    /// reverse proxy: `https://clockblock.example.org`, a path allowed.
    /// Without it, enrolled devices use the address they enrolled with.
    pub public_url: Option<String>,
    /// Honour devices in dev mode: their changes apply at once and they can
    /// apply a waiting change now ([ADR 0036](../../docs/adr/0036-dev-mode.md),
    /// [ADR 0039](../../docs/adr/0039-personal-sync.md)). For trying
    /// clockblock out, never for people who rely on it. Off by default.
    pub dev_mode: bool,
    pub database: Database,
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Database {
    /// A libpq-style connection string: a URL
    /// (`postgresql://user:password@host/clockblock`) or key-value pairs
    /// (`host=/run/postgresql dbname=clockblock`).
    pub url: String,
    pub max_connections: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: DEFAULT_LISTEN.parse().expect("valid default address"),
            public_url: None,
            dev_mode: false,
            database: Database::default(),
        }
    }
}

impl Default for Database {
    fn default() -> Self {
        Self {
            url: String::new(),
            max_connections: DEFAULT_MAX_CONNECTIONS,
        }
    }
}

/// The URL can hold a password: never print it.
impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database")
            .field("url", &"<redacted>")
            .field("max_connections", &self.max_connections)
            .finish()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("{path}: {message}")]
    Parse { path: String, message: String },
    #[error("{name}: {message}")]
    Env { name: &'static str, message: String },
    #[error("no database: set database.url or {ENV_DATABASE_URL}")]
    MissingDatabaseUrl,
    #[error("database.url: {0}")]
    DatabaseUrl(String),
    #[error("database.max_connections must be at least 1")]
    MaxConnections,
    #[error("public_url: {0}")]
    PublicUrl(String),
}

impl Config {
    /// Reads `path` if given, then applies the process environment.
    pub fn load(path: Option<&Path>) -> Result<Self, ConfigError> {
        let file = match path {
            Some(p) => {
                let text = std::fs::read_to_string(p).map_err(|source| ConfigError::Read {
                    path: p.display().to_string(),
                    source,
                })?;
                Some((p.display().to_string(), text))
            }
            None => None,
        };
        Self::from_parts(
            file.as_ref().map(|(p, t)| (p.as_str(), t.as_str())),
            &|name| std::env::var(name).ok(),
        )
    }

    /// `file` is `(where it came from, its text)`; `env` looks a variable up.
    pub fn from_parts(
        file: Option<(&str, &str)>,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let mut config: Config = match file {
            Some((path, text)) => toml::from_str(text).map_err(|e| ConfigError::Parse {
                path: path.to_owned(),
                message: e.message().to_owned(),
            })?,
            None => Config::default(),
        };
        if let Some(v) = env(ENV_LISTEN) {
            config.listen = v.parse().map_err(|_| ConfigError::Env {
                name: ENV_LISTEN,
                message: format!("not an address and port: {v:?}"),
            })?;
        }
        if let Some(v) = env(ENV_PUBLIC_URL) {
            config.public_url = Some(v).filter(|v| !v.trim().is_empty());
        }
        if let Some(v) = env(ENV_DEV_MODE) {
            config.dev_mode = match v.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => true,
                "0" | "false" | "no" | "off" | "" => false,
                _ => {
                    return Err(ConfigError::Env {
                        name: ENV_DEV_MODE,
                        message: format!("not true or false: {v:?}"),
                    });
                }
            };
        }
        if let Some(v) = env(ENV_DATABASE_URL) {
            config.database.url = v;
        }
        if let Some(v) = env(ENV_DATABASE_MAX_CONNECTIONS) {
            config.database.max_connections = v.parse().map_err(|_| ConfigError::Env {
                name: ENV_DATABASE_MAX_CONNECTIONS,
                message: format!("not a number: {v:?}"),
            })?;
        }
        config.public_url = config
            .public_url
            .as_deref()
            .map(clean_public_url)
            .transpose()?;
        config.postgres()?;
        if config.database.max_connections == 0 {
            return Err(ConfigError::MaxConnections);
        }
        Ok(config)
    }

    /// The parsed connection settings.
    pub fn postgres(&self) -> Result<tokio_postgres::Config, ConfigError> {
        if self.database.url.trim().is_empty() {
            return Err(ConfigError::MissingDatabaseUrl);
        }
        // tokio-postgres's message names the problem, not the string.
        self.database
            .url
            .parse()
            .map_err(|e: tokio_postgres::Error| ConfigError::DatabaseUrl(e.to_string()))
    }
}

/// `http(s)://host[:port][/path]`, without a trailing slash.
fn clean_public_url(url: &str) -> Result<String, ConfigError> {
    let url = url.trim().trim_end_matches('/');
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| ConfigError::PublicUrl("must start with https:// or http://".into()))?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err(ConfigError::PublicUrl("no host".into()));
    }
    if rest.contains(['?', '#']) || rest.chars().any(char::is_whitespace) {
        return Err(ConfigError::PublicUrl(
            "no query, fragment or spaces allowed".into(),
        ));
    }
    Ok(url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }

    #[test]
    fn defaults_need_only_a_database() {
        let c = Config::from_parts(None, &env_of(&[(ENV_DATABASE_URL, "host=/tmp")])).unwrap();
        assert_eq!(c.listen, DEFAULT_LISTEN.parse().unwrap());
        assert_eq!(c.database.max_connections, DEFAULT_MAX_CONNECTIONS);
        assert!(!c.dev_mode);
        assert!(matches!(
            Config::from_parts(None, &env_of(&[])),
            Err(ConfigError::MissingDatabaseUrl)
        ));
    }

    #[test]
    fn environment_wins_over_the_file() {
        let file = r#"
            listen = "0.0.0.0:9000"
            [database]
            url = "postgresql://clockblock@db/clockblock"
            max_connections = 4
        "#;
        let c = Config::from_parts(Some(("c.toml", file)), &env_of(&[])).unwrap();
        assert_eq!(c.listen, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(c.database.max_connections, 4);

        let env = env_of(&[
            (ENV_LISTEN, "[::]:8081"),
            (ENV_DATABASE_URL, "host=/run/postgresql dbname=cb"),
            (ENV_DATABASE_MAX_CONNECTIONS, "2"),
        ]);
        let c = Config::from_parts(Some(("c.toml", file)), &env).unwrap();
        assert_eq!(c.listen, "[::]:8081".parse().unwrap());
        assert_eq!(c.database.url, "host=/run/postgresql dbname=cb");
        assert_eq!(c.database.max_connections, 2);
    }

    #[test]
    fn dev_mode_is_a_yes_or_no() {
        let db = (ENV_DATABASE_URL, "host=/tmp");
        let dev = |v: &str| {
            Config::from_parts(None, &env_of(&[db, (ENV_DEV_MODE, v)]))
                .map(|c| c.dev_mode)
                .map_err(|e| e.to_string())
        };
        assert_eq!(dev("true"), Ok(true));
        assert_eq!(dev(" ON "), Ok(true));
        assert_eq!(dev("0"), Ok(false));
        assert!(dev("maybe").unwrap_err().contains(ENV_DEV_MODE));
        let file = "dev_mode = true\n[database]\nurl = \"host=/tmp\"\n";
        assert!(
            Config::from_parts(Some(("c.toml", file)), &env_of(&[]))
                .unwrap()
                .dev_mode
        );
    }

    #[test]
    fn mistakes_are_refused_with_their_place() {
        let typo = "[database]\nurl = \"host=/tmp\"\nmax_conections = 3\n";
        let err = Config::from_parts(Some(("c.toml", typo)), &env_of(&[])).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("c.toml: unknown field `max_conections`")
        );

        let env = env_of(&[(ENV_DATABASE_URL, "host=/tmp"), (ENV_LISTEN, "8080")]);
        let err = Config::from_parts(None, &env).unwrap_err();
        assert!(err.to_string().starts_with(ENV_LISTEN), "{err}");

        let env = env_of(&[(ENV_DATABASE_URL, "postgresql://h:notaport/db")]);
        assert!(matches!(
            Config::from_parts(None, &env),
            Err(ConfigError::DatabaseUrl(_))
        ));

        let env = env_of(&[
            (ENV_DATABASE_URL, "host=/tmp"),
            (ENV_DATABASE_MAX_CONNECTIONS, "0"),
        ]);
        assert!(matches!(
            Config::from_parts(None, &env),
            Err(ConfigError::MaxConnections)
        ));
    }

    #[test]
    fn public_urls_are_checked_and_trimmed() {
        let db = (ENV_DATABASE_URL, "host=/tmp");
        let ok = |url: &str| {
            Config::from_parts(None, &env_of(&[db, (ENV_PUBLIC_URL, url)]))
                .map(|c| c.public_url)
                .map_err(|e| e.to_string())
        };
        assert_eq!(
            ok("https://cb.example.org/"),
            Ok(Some("https://cb.example.org".into()))
        );
        assert_eq!(
            ok("http://192.168.1.20:8080"),
            Ok(Some("http://192.168.1.20:8080".into()))
        );
        assert_eq!(
            ok("https://h/clockblock/"),
            Ok(Some("https://h/clockblock".into()))
        );
        assert_eq!(ok(""), Ok(None));
        for bad in [
            "cb.example.org",
            "ftp://h",
            "https://",
            "https:///x",
            "https://h?x=1",
        ] {
            assert!(ok(bad).unwrap_err().starts_with("public_url"), "{bad}");
        }
        let file = "public_url = \"https://h/\"\n[database]\nurl = \"host=/tmp\"\n";
        let c = Config::from_parts(Some(("c.toml", file)), &env_of(&[])).unwrap();
        assert_eq!(c.public_url.as_deref(), Some("https://h"));
    }

    #[test]
    fn the_password_never_shows() {
        let env = env_of(&[(ENV_DATABASE_URL, "postgresql://u:hunter22@db/cb")]);
        let c = Config::from_parts(None, &env).unwrap();
        assert!(!format!("{c:?}").contains("hunter22"));
        let env = env_of(&[(ENV_DATABASE_URL, "postgresql://u:hunter22@db:x/cb")]);
        let err = Config::from_parts(None, &env).unwrap_err();
        assert!(!err.to_string().contains("hunter22"), "{err}");
    }
}
