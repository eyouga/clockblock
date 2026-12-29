//! Deployment settings: an optional `clockblock.toml`, then `CLOCKBLOCK_*`
//! environment variables, which win
//! ([server.md §5](../../docs/server.md#5-configuration)). Everything
//! user-facing (rules, circles, defaults) lives in the database instead.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use clockblock_model::history::Keep;
use ipnet::IpNet;
use serde::Deserialize;
use url::Url;

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8080";
pub const DEFAULT_MAX_CONNECTIONS: usize = 10;

/// The environment variables read, in the order they are applied.
pub const ENV_LISTEN: &str = "CLOCKBLOCK_LISTEN";
pub const ENV_PUBLIC_URL: &str = "CLOCKBLOCK_PUBLIC_URL";
pub const ENV_DATABASE_URL: &str = "CLOCKBLOCK_DATABASE_URL";
pub const ENV_DATABASE_MAX_CONNECTIONS: &str = "CLOCKBLOCK_DATABASE_MAX_CONNECTIONS";
pub const ENV_DEV_MODE: &str = "CLOCKBLOCK_DEV_MODE";
pub const ENV_TRUSTED_PROXIES: &str = "CLOCKBLOCK_TRUSTED_PROXIES";
pub const ENV_HISTORY_MAX_DETAIL: &str = "CLOCKBLOCK_HISTORY_MAX_DETAIL";
pub const ENV_HISTORY_TITLES: &str = "CLOCKBLOCK_HISTORY_TITLES";
pub const ENV_OIDC_ISSUER: &str = "CLOCKBLOCK_OIDC_ISSUER";
pub const ENV_OIDC_CLIENT_ID: &str = "CLOCKBLOCK_OIDC_CLIENT_ID";
pub const ENV_OIDC_CLIENT_SECRET: &str = "CLOCKBLOCK_OIDC_CLIENT_SECRET";
pub const ENV_OIDC_CLIENT_SECRET_FILE: &str = "CLOCKBLOCK_OIDC_CLIENT_SECRET_FILE";
pub const ENV_OIDC_SCOPES: &str = "CLOCKBLOCK_OIDC_SCOPES";
pub const ENV_OIDC_ADMIN_CLAIM: &str = "CLOCKBLOCK_OIDC_ADMIN_CLAIM";
pub const ENV_OIDC_ADMIN_VALUE: &str = "CLOCKBLOCK_OIDC_ADMIN_VALUE";
pub const ENV_OIDC_NAME: &str = "CLOCKBLOCK_OIDC_NAME";
pub const ENV_OIDC_CA_FILE: &str = "CLOCKBLOCK_OIDC_CA_FILE";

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
    /// Reverse proxies whose `X-Forwarded-For` is believed: networks
    /// (`10.42.0.0/16`) or single addresses. Limits per client address need
    /// it behind a proxy; without it everyone looks like the proxy.
    #[serde(deserialize_with = "networks")]
    pub trusted_proxies: Vec<IpNet>,
    pub database: Database,
    pub history: History,
    /// The identity provider people sign in with
    /// ([auth.md §1](../../docs/auth.md#1-oidc)). Without it nobody can
    /// sign in on the web, and only an operator can issue device codes.
    pub oidc: Option<Oidc>,
}

/// The most the server keeps of what people did on their devices, for those
/// who agreed to send it ([ADR 0043](../../docs/adr/0043-history.md)). Each
/// chooses within it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct History {
    /// `off`, a length (`90d`, `2y`) or `forever`. A shorter one deletes a
    /// week after the server starts with it.
    pub max_detail: Keep,
    /// Whether window titles and page addresses may be part of it. Turning
    /// this off leaves those already there.
    pub titles: bool,
}

impl Default for History {
    fn default() -> Self {
        Self {
            max_detail: Keep::Forever,
            titles: true,
        }
    }
}

/// An OpenID Connect client, registered at the provider with the redirect
/// address `<public_url>/api/v1/auth/callback`.
#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Oidc {
    /// Exactly as the provider writes it, trailing slash included.
    pub issuer: String,
    pub client_id: String,
    /// Or `client_secret_file`. Neither: a public client, PKCE alone.
    pub client_secret: Option<String>,
    /// Read when the server starts, into `client_secret`.
    pub client_secret_file: Option<PathBuf>,
    /// Asked for on top of `openid`. The standard's `profile` gives a name;
    /// a claim for admins often needs another, named by the provider.
    pub scopes: Vec<String>,
    /// The claim that says who is an instance admin, and the value it must
    /// have or contain. A path (`realm_access.roles`) reaches inside
    /// objects. No standard names one, so there is no default: without both,
    /// nobody is an admin.
    pub admin_claim: Option<String>,
    pub admin_value: Option<String>,
    /// What the sign-in button calls the provider; its host by default.
    pub name: Option<String>,
    /// PEM file of the authorities to trust for the provider's certificate,
    /// instead of the public ones.
    pub ca_file: Option<PathBuf>,
}

impl Default for Oidc {
    fn default() -> Self {
        Self {
            issuer: String::new(),
            client_id: String::new(),
            client_secret: None,
            client_secret_file: None,
            scopes: vec!["profile".into()],
            admin_claim: None,
            admin_value: None,
            name: None,
            ca_file: None,
        }
    }
}

/// Never print the secret.
impl fmt::Debug for Oidc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Oidc")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "<redacted>"),
            )
            .field("scopes", &self.scopes)
            .field("admin_claim", &self.admin_claim)
            .field("admin_value", &self.admin_value)
            .field("name", &self.name)
            .field("ca_file", &self.ca_file)
            .finish_non_exhaustive()
    }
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
            trusted_proxies: Vec::new(),
            database: Database::default(),
            history: History::default(),
            oidc: None,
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
    #[error("oidc.{key}: {message}")]
    Oidc { key: &'static str, message: String },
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
            config.dev_mode = yes_or_no(ENV_DEV_MODE, &v)?.unwrap_or(false);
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
        if let Some(v) = env(ENV_TRUSTED_PROXIES) {
            config.trusted_proxies = v
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(network)
                .collect::<Result<_, _>>()
                .map_err(|message| ConfigError::Env {
                    name: ENV_TRUSTED_PROXIES,
                    message,
                })?;
        }
        if let Some(v) = env(ENV_HISTORY_MAX_DETAIL).filter(|v| !v.trim().is_empty()) {
            config.history.max_detail = v.parse().map_err(|message| ConfigError::Env {
                name: ENV_HISTORY_MAX_DETAIL,
                message,
            })?;
        }
        if let Some(v) = env(ENV_HISTORY_TITLES) {
            config.history.titles =
                yes_or_no(ENV_HISTORY_TITLES, &v)?.unwrap_or(config.history.titles);
        }
        config.public_url = config
            .public_url
            .as_deref()
            .map(clean_public_url)
            .transpose()?;
        oidc_from_env(&mut config.oidc, env);
        if let Some(oidc) = &mut config.oidc {
            oidc.finish(config.public_url.as_deref())?;
        }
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

/// `None` if empty.
fn yes_or_no(name: &'static str, v: &str) -> Result<Option<bool>, ConfigError> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(Some(true)),
        "0" | "false" | "no" | "off" => Ok(Some(false)),
        "" => Ok(None),
        _ => Err(ConfigError::Env {
            name,
            message: format!("not true or false: {v:?}"),
        }),
    }
}

/// An empty variable is one that is not set, as deployment tools write it.
fn oidc_from_env(oidc: &mut Option<Oidc>, env: &dyn Fn(&str) -> Option<String>) {
    let mut set = |name: &str, apply: &dyn Fn(&mut Oidc, String)| {
        if let Some(v) = env(name).map(|v| v.trim().to_owned())
            && !v.is_empty()
        {
            apply(oidc.get_or_insert_with(Oidc::default), v);
        }
    };
    set(ENV_OIDC_ISSUER, &|o, v| o.issuer = v);
    set(ENV_OIDC_CLIENT_ID, &|o, v| o.client_id = v);
    // A secret given one way replaces one the file gave the other way.
    set(ENV_OIDC_CLIENT_SECRET, &|o, v| {
        o.client_secret = Some(v);
        o.client_secret_file = None;
    });
    set(ENV_OIDC_CLIENT_SECRET_FILE, &|o, v| {
        o.client_secret_file = Some(v.into());
        if env(ENV_OIDC_CLIENT_SECRET).is_none_or(|s| s.trim().is_empty()) {
            o.client_secret = None;
        }
    });
    set(ENV_OIDC_SCOPES, &|o, v| {
        o.scopes = v.split_whitespace().map(str::to_owned).collect();
    });
    set(ENV_OIDC_ADMIN_CLAIM, &|o, v| o.admin_claim = Some(v));
    set(ENV_OIDC_ADMIN_VALUE, &|o, v| o.admin_value = Some(v));
    set(ENV_OIDC_NAME, &|o, v| o.name = Some(v));
    set(ENV_OIDC_CA_FILE, &|o, v| o.ca_file = Some(v.into()));
}

impl Oidc {
    /// Checks the settings against each other and reads the secret's file.
    fn finish(&mut self, public_url: Option<&str>) -> Result<(), ConfigError> {
        let bad = |key, message: &str| {
            Err(ConfigError::Oidc {
                key,
                message: message.to_owned(),
            })
        };
        if self.issuer.is_empty() {
            return bad("issuer", "missing");
        }
        if self.client_id.is_empty() {
            return bad("client_id", "missing");
        }
        if !encrypted_or_local(&self.issuer) {
            return bad("issuer", "must start with https://");
        }
        // Session cookies only travel encrypted, and the provider sends
        // people back to this address.
        match public_url {
            None => return bad("issuer", "signing in needs public_url"),
            Some(url) if !encrypted_or_local(url) => {
                return bad("issuer", "signing in needs an https:// public_url");
            }
            Some(_) => {}
        }
        if let Some(path) = &self.client_secret_file {
            if self.client_secret.is_some() {
                return bad("client_secret", "client_secret_file is set too: keep one");
            }
            let secret = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
                path: path.display().to_string(),
                source,
            })?;
            self.client_secret = Some(secret.trim().to_owned());
        }
        if self.client_secret.as_deref() == Some("") {
            return bad("client_secret", "empty");
        }
        match (&self.admin_claim, &self.admin_value) {
            (Some(_), None) => return bad("admin_value", "admin_claim is set: which value?"),
            (None, Some(_)) => return bad("admin_claim", "admin_value is set: in which claim?"),
            _ => {}
        }
        self.scopes.retain(|s| s != "openid");
        Ok(())
    }
}

/// `https://`, or plain `http://` to this very machine.
pub fn encrypted_or_local(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
            Some(url::Host::Ipv4(a)) => a.is_loopback(),
            Some(url::Host::Ipv6(a)) => a.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

/// `10.42.0.0/16`, or one address.
fn network(text: &str) -> Result<IpNet, String> {
    text.parse::<IpNet>()
        .or_else(|_| text.parse::<IpAddr>().map(IpNet::from))
        .map_err(|_| format!("not a network or an address: {text:?}"))
}

fn networks<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<IpNet>, D::Error> {
    Vec::<String>::deserialize(d)?
        .iter()
        .map(|t| network(t).map_err(serde::de::Error::custom))
        .collect()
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
    fn the_admin_limits_history() {
        let of = |vars: &[(&str, &str)], file: &str| {
            let file = format!("{file}\n[database]\nurl = \"host=/tmp\"\n");
            Config::from_parts(Some(("c.toml", &file)), &env_of(vars))
                .map(|c| (c.history.max_detail.to_string(), c.history.titles))
                .map_err(|e| e.to_string())
        };
        let file = "[history]\nmax_detail = \"2y\"\ntitles = false";
        assert_eq!(of(&[], ""), Ok(("forever".into(), true)));
        assert_eq!(of(&[], file), Ok(("2y".into(), false)));
        let env = [(ENV_HISTORY_MAX_DETAIL, "90d"), (ENV_HISTORY_TITLES, "yes")];
        assert_eq!(of(&env, file), Ok(("90d".into(), true)));
        let empty = [(ENV_HISTORY_MAX_DETAIL, ""), (ENV_HISTORY_TITLES, " ")];
        assert_eq!(of(&empty, file), Ok(("2y".into(), false)));
        let bad = of(&[(ENV_HISTORY_MAX_DETAIL, "long")], "").unwrap_err();
        assert!(bad.contains(ENV_HISTORY_MAX_DETAIL), "{bad}");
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

    const DB: (&str, &str) = (ENV_DATABASE_URL, "host=/tmp");

    fn oidc_with(vars: &[(&str, &str)]) -> Result<Option<Oidc>, String> {
        let mut all = vec![
            DB,
            (ENV_PUBLIC_URL, "https://cb.example.org"),
            (ENV_OIDC_ISSUER, "https://auth.example.org"),
            (ENV_OIDC_CLIENT_ID, "clockblock"),
        ];
        all.retain(|(k, _)| vars.iter().all(|(name, _)| name != k));
        all.extend_from_slice(vars);
        Config::from_parts(None, &env_of(&all))
            .map(|c| c.oidc)
            .map_err(|e| e.to_string())
    }

    #[test]
    fn an_identity_provider_is_optional_and_complete() {
        // Empty variables are what a template leaves behind: not set.
        let none = [
            (ENV_OIDC_ISSUER, ""),
            (ENV_OIDC_CLIENT_ID, " "),
            (ENV_OIDC_CLIENT_SECRET, ""),
        ];
        assert_eq!(oidc_with(&none), Ok(None));

        let o = oidc_with(&[
            (ENV_OIDC_CLIENT_SECRET, "hunter22"),
            (ENV_OIDC_ADMIN_CLAIM, "roles"),
            (ENV_OIDC_ADMIN_VALUE, "admins"),
            (ENV_OIDC_SCOPES, "openid profile  email"),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(o.client_secret.as_deref(), Some("hunter22"));
        assert_eq!(o.scopes, ["profile", "email"]);
        assert_eq!(
            (o.admin_claim.as_deref(), o.admin_value.as_deref()),
            (Some("roles"), Some("admins"))
        );
        assert!(!format!("{o:?}").contains("hunter22"));

        for (vars, expected) in [
            (vec![(ENV_OIDC_CLIENT_ID, "")], "client_id"),
            (vec![(ENV_OIDC_ISSUER, "")], "issuer"),
            (vec![(ENV_OIDC_ADMIN_CLAIM, "roles")], "which value"),
            (vec![(ENV_OIDC_ADMIN_VALUE, "admins")], "which claim"),
            (vec![(ENV_OIDC_ISSUER, "http://auth.example.org")], "https"),
            (vec![(ENV_PUBLIC_URL, "http://192.168.1.20:8080")], "https"),
            (vec![(ENV_PUBLIC_URL, "")], "public_url"),
            (
                vec![(ENV_OIDC_CLIENT_SECRET_FILE, "/nonexistent/secret")],
                "/nonexistent/secret",
            ),
        ] {
            let err = oidc_with(&vars).unwrap_err();
            assert!(err.contains(expected), "{vars:?}: {err}");
        }
        // Trying it out on one machine needs no certificate.
        let local = [
            (ENV_PUBLIC_URL, "http://localhost:8080"),
            (ENV_OIDC_ISSUER, "http://127.0.0.1:9091"),
        ];
        assert!(oidc_with(&local).unwrap().is_some());
    }

    #[test]
    fn the_client_secret_can_come_from_a_file() {
        let path = std::env::temp_dir().join(format!("cb-secret-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, "hunter22\n").unwrap();
        let file = path.to_str().unwrap();
        let o = oidc_with(&[(ENV_OIDC_CLIENT_SECRET_FILE, file)]);
        assert_eq!(
            o.unwrap().unwrap().client_secret.as_deref(),
            Some("hunter22")
        );
        let both = oidc_with(&[
            (ENV_OIDC_CLIENT_SECRET_FILE, file),
            (ENV_OIDC_CLIENT_SECRET, "x"),
        ]);
        assert!(both.unwrap_err().contains("keep one"));
        std::fs::write(&path, "\n").unwrap();
        let empty = oidc_with(&[(ENV_OIDC_CLIENT_SECRET_FILE, file)]);
        assert!(empty.unwrap_err().contains("empty"));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_file_can_describe_all_of_it() {
        let file = r#"
            public_url = "https://cb.example.org"
            trusted_proxies = ["10.42.0.0/16", "192.168.1.201"]
            [database]
            url = "host=/tmp"
            [oidc]
            issuer = "https://auth.example.org/realms/home/"
            client_id = "clockblock"
            admin_claim = "realm_access.roles"
            admin_value = "clockblock-admins"
        "#;
        let c = Config::from_parts(Some(("c.toml", file)), &env_of(&[])).unwrap();
        assert_eq!(c.trusted_proxies.len(), 2);
        assert_eq!(c.trusted_proxies[1].to_string(), "192.168.1.201/32");
        let o = c.oidc.unwrap();
        assert_eq!(o.issuer, "https://auth.example.org/realms/home/");
        assert_eq!(o.scopes, ["profile"]);
    }

    #[test]
    fn trusted_proxies_are_networks() {
        let of = |v: &str| {
            Config::from_parts(None, &env_of(&[DB, (ENV_TRUSTED_PROXIES, v)]))
                .map(|c| c.trusted_proxies.iter().map(IpNet::to_string).collect())
                .map_err(|e| e.to_string())
        };
        let expect: Vec<String> = vec!["10.42.0.0/16".into(), "::1/128".into()];
        assert_eq!(of("10.42.0.0/16, ::1"), Ok(expect));
        assert_eq!(of(""), Ok(vec![]));
        assert!(of("traefik").unwrap_err().contains("traefik"));
    }
}
