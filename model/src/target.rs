//! What is observed and enforced ([client.md §4](../../docs/client.md)).

use crate::category::{app_matches, domain_matches};

/// A concrete thing an adapter observes or enforces.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Target {
    /// Platform identifier: a macOS bundle id (`com.apple.Safari`), an
    /// Android package (`com.instagram.android`), a desktop file… An Android
    /// app may carry a section (`com.instagram.android/reels`,
    /// [ADR 0045](../../docs/adr/0045-parts-of-android-apps.md)); clients that
    /// predate sections never match one (fail closed).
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
            platform_id: normalize_app(&platform_id.into()),
        }
    }

    /// A host or a site (`instagram.com/direct`); URLs are accepted.
    pub fn domain(site: &str) -> Self {
        Target::Domain {
            host: normalize_site(site),
        }
    }

    /// Whether what is written here covers what is observed: an app with its
    /// sections, a site with its subdomains and what is below its path.
    pub fn covers(&self, observed: &Target) -> bool {
        match (self, observed) {
            (Target::App { platform_id: p }, Target::App { platform_id }) => {
                app_matches(p, platform_id)
            }
            (Target::Domain { host: p }, Target::Domain { host }) => domain_matches(p, host),
            _ => false,
        }
    }

    /// How specific this is among what covers the same thing: the longer host
    /// first, then the longer section. Enforcers apply the most specific entry.
    pub fn specificity(&self) -> (usize, usize) {
        match self {
            Target::App { platform_id } => (0, split_site(platform_id).1.map_or(0, str::len)),
            Target::Domain { host } => site_specificity(host),
        }
    }
}

/// ` com.Instagram.android/Reels/ ` → `com.Instagram.android/reels`: the id
/// as its platform writes it, the section in lower case.
pub fn normalize_app(id: &str) -> String {
    let id = id.trim();
    match split_site(id) {
        (app, Some(section)) => {
            app.to_owned() + &section.trim_end_matches('/').to_ascii_lowercase()
        }
        (app, None) => app.to_owned(),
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

/// `instagram.com/direct` → (`instagram.com`, `Some("/direct")`), and an app
/// and its section alike. Expects them normalised.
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
    fn apps_carry_sections() {
        let app = |s: &str| Target::app(s);
        let Target::App { platform_id } = app(" com.Instagram.Android/Reels/ ") else {
            unreachable!()
        };
        assert_eq!(platform_id, "com.Instagram.Android/reels");
        let (ig, reels) = (
            app("com.instagram.android"),
            app("com.instagram.android/reels"),
        );
        assert!(ig.covers(&reels) && ig.covers(&app("COM.instagram.android")));
        assert!(reels.covers(&app("com.Instagram.android/reels/from-friends")));
        assert!(!reels.covers(&ig) && !reels.covers(&app("com.instagram.android/reelsy")));
        assert!(!app("com.instagram").covers(&ig));
        assert!(!app("").covers(&ig));
        assert!(!app("instagram.com").covers(&Target::domain("instagram.com")));
        assert!(reels.specificity() > ig.specificity());
    }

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
