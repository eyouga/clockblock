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
    /// A **site**: a host, optionally followed by a path section
    /// (`instagram.com/direct`, [ADR 0035](../../docs/adr/0035-category-includes-templates-site-sections.md)),
    /// normalised with [`normalize_site`]. The field keeps its name so older
    /// clients read it; they never match a site with a path (fail closed).
    Domain { host: String },
}

impl Target {
    pub fn app(platform_id: impl Into<String>) -> Self {
        Target::App {
            platform_id: platform_id.into(),
        }
    }

    /// A host or a site (`instagram.com/direct`); URLs are accepted.
    pub fn domain(site: &str) -> Self {
        Target::Domain {
            host: normalize_site(site),
        }
    }
}

/// Lower case, no surrounding spaces, no trailing dot.
pub fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// `https://M.YouTube.com./Shorts/?x#y` → `m.youtube.com/shorts`: no scheme,
/// query, fragment or trailing slash, lower case. A host alone stays a host.
pub fn normalize_site(site: &str) -> String {
    let s = site.trim();
    let s = s.split_once("://").map_or(s, |(_, rest)| rest);
    let s = &s[..s.find(['?', '#']).unwrap_or(s.len())];
    let (host, path) = s.find('/').map_or((s, ""), |i| s.split_at(i));
    let host = normalize_host(host);
    let path = path.trim_end_matches('/').to_lowercase();
    if host.is_empty() || path.is_empty() {
        host
    } else {
        host + &path
    }
}

/// `instagram.com/direct` → (`instagram.com`, `Some("/direct")`). Expects a
/// normalised site.
pub fn split_site(site: &str) -> (&str, Option<&str>) {
    match site.find('/') {
        Some(i) => (&site[..i], Some(&site[i..])),
        None => (site, None),
    }
}

/// How specific a site is: the longer host first, then the longer path.
/// Enforcers apply the most specific entry that covers what they observe.
pub fn site_specificity(site: &str) -> (usize, usize) {
    let (host, path) = split_site(site);
    (host.len(), path.map_or(0, str::len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_normalise() {
        assert_eq!(normalize_site(" YouTube.com. "), "youtube.com");
        assert_eq!(
            normalize_site("https://M.YouTube.com./Shorts/?x=1#t"),
            "m.youtube.com/shorts"
        );
        assert_eq!(normalize_site("instagram.com/"), "instagram.com");
        assert_eq!(normalize_site("x.com/i/chat/"), "x.com/i/chat");
        assert_eq!(normalize_site("/direct"), "");
        assert_eq!(split_site("x.com/i/chat"), ("x.com", Some("/i/chat")));
        assert_eq!(split_site("x.com"), ("x.com", None));
        assert!(site_specificity("www.instagram.com") > site_specificity("instagram.com/direct"));
        assert!(site_specificity("instagram.com/direct") > site_specificity("instagram.com"));
    }
}
