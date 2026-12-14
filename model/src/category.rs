//! Categories and matchers ([rules.md §1](../../docs/rules.md#1-categories-and-matchers)).
//!
//! v0 supports `app_id` and `domain` matchers. `exe`/`desktop_file` and the
//! title/URL regexes come with the platforms that observe them.

use crate::target::{Target, normalize_host};

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct CategoryId(pub String);

impl CategoryId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum Matcher {
    /// App identifier (macOS bundle id, Android package). Case-insensitive.
    AppId { pattern: String },
    /// Domain, always including its subdomains (`youtube.com` covers
    /// `m.youtube.com`). Enforcers apply the most specific entry.
    Domain { pattern: String },
}

impl Matcher {
    pub fn matches(&self, target: &Target) -> bool {
        match (self, target) {
            (Matcher::AppId { pattern }, Target::App { platform_id }) => {
                pattern.eq_ignore_ascii_case(platform_id)
            }
            (Matcher::Domain { pattern }, Target::Domain { host }) => domain_matches(pattern, host),
            _ => false,
        }
    }

    /// The concrete target an enforcer receives for this matcher.
    pub fn to_target(&self) -> Target {
        match self {
            Matcher::AppId { pattern } => Target::app(pattern.trim()),
            Matcher::Domain { pattern } => Target::domain(pattern),
        }
    }
}

/// `youtube.com` matches `youtube.com` and `m.youtube.com`, never
/// `notyoutube.com`.
pub fn domain_matches(pattern: &str, host: &str) -> bool {
    let (p, h) = (normalize_host(pattern), normalize_host(host));
    if p.is_empty() {
        return false;
    }
    if h == p {
        return true;
    }
    h.len() > p.len() && h.ends_with(&p) && h.as_bytes()[h.len() - p.len() - 1] == b'.'
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: CategoryId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Versioned preset whose matchers are added to `matchers` when the
    /// bundle is applied (`clockblock/social@1`). Pinned: a new preset
    /// version only applies when the bundle names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default)]
    pub matchers: Vec<Matcher>,
}

impl Category {
    pub fn matches(&self, target: &Target) -> bool {
        self.matchers.iter().any(|m| m.matches(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_include_subdomains_only_on_dot_boundaries() {
        assert!(domain_matches("youtube.com", "youtube.com"));
        assert!(domain_matches("youtube.com", "M.YouTube.com."));
        assert!(!domain_matches("youtube.com", "notyoutube.com"));
        assert!(!domain_matches("", "youtube.com"));
    }

    #[test]
    fn matchers_only_match_their_kind() {
        let app = Matcher::AppId {
            pattern: "com.Instagram.android".into(),
        };
        assert!(app.matches(&Target::app("com.instagram.android")));
        assert!(!app.matches(&Target::domain("instagram.com")));
        let cat = Category {
            id: CategoryId::new("social"),
            name: "Social".into(),
            preset: None,
            matchers: vec![
                app,
                Matcher::Domain {
                    pattern: "instagram.com".into(),
                },
            ],
        };
        assert!(cat.matches(&Target::domain("www.instagram.com")));
        assert!(!cat.matches(&Target::app("com.apple.Safari")));
    }
}
