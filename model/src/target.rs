//! What is observed and enforced ([client.md §4](../../docs/client.md)).

/// A concrete thing an adapter observes or enforces.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Target {
    /// Platform identifier: a macOS bundle id (`com.apple.Safari`), an
    /// Android package (`com.instagram.android`), a desktop file…
    App { platform_id: String },
    /// A host name, normalised with [`normalize_host`].
    Domain { host: String },
}

impl Target {
    pub fn app(platform_id: impl Into<String>) -> Self {
        Target::App {
            platform_id: platform_id.into(),
        }
    }

    pub fn domain(host: &str) -> Self {
        Target::Domain {
            host: normalize_host(host),
        }
    }
}

/// Lower case, no surrounding spaces, no trailing dot.
pub fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}
