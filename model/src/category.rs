//! Categories and matchers ([rules.md §1](../../docs/rules.md#1-categories-and-matchers),
//! [ADR 0035](../../docs/adr/0035-category-includes-templates-site-sections.md)).
//!
//! v0 supports `app_id` and `domain` matchers; a domain may carry a path
//! section. `exe`/`desktop_file` and the title/URL regexes come with the
//! platforms that observe them. Categories can include other categories and
//! leave matchers out.

use std::collections::{BTreeMap, BTreeSet};

use crate::target::{Target, normalize_app, normalize_host, normalize_site, split_site};

#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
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
    /// App identifier (macOS bundle id, Android package), optionally with a
    /// section (`com.instagram.android/reels`,
    /// [ADR 0045](../../docs/adr/0045-parts-of-android-apps.md)).
    /// Case-insensitive; without a section it covers all of them.
    AppId { pattern: String },
    /// Domain, always including its subdomains (`youtube.com` covers
    /// `m.youtube.com`), optionally with a path section
    /// (`instagram.com/direct` covers `/direct/t/1`, not `/directory`).
    /// Enforcers apply the most specific entry.
    Domain { pattern: String },
}

impl Matcher {
    pub fn matches(&self, target: &Target) -> bool {
        match (self, target) {
            (Matcher::AppId { pattern }, Target::App { platform_id }) => {
                app_matches(pattern, platform_id)
            }
            (Matcher::Domain { pattern }, Target::Domain { host }) => domain_matches(pattern, host),
            _ => false,
        }
    }

    /// The concrete target an enforcer receives for this matcher.
    pub fn to_target(&self) -> Target {
        match self {
            Matcher::AppId { pattern } => Target::app(pattern.as_str()),
            Matcher::Domain { pattern } => Target::domain(pattern),
        }
    }
}

/// `youtube.com` matches `youtube.com` and `m.youtube.com`, never
/// `notyoutube.com`. With a path, `instagram.com/direct` matches
/// `www.instagram.com/direct` and `instagram.com/direct/t/1`, never
/// `instagram.com` or `instagram.com/directory`. Case-insensitive.
pub fn domain_matches(pattern: &str, site: &str) -> bool {
    let (p, s) = (normalize_site(pattern), normalize_site(site));
    let ((ph, pp), (sh, sp)) = (split_site(&p), split_site(&s));
    host_matches(ph, sh) && path_covers(pp, sp)
}

/// `com.instagram.android` matches the app and all its sections,
/// `com.instagram.android/reels` that section and what is below it
/// (`/reels/from-friends`), never the rest of the app. Case-insensitive.
pub fn app_matches(pattern: &str, id: &str) -> bool {
    let (p, i) = (normalize_app(pattern), normalize_app(id));
    let ((pa, ps), (ia, is)) = (split_site(&p), split_site(&i));
    !pa.is_empty() && pa.eq_ignore_ascii_case(ia) && path_covers(ps, is)
}

/// `/direct` covers `/direct` and `/direct/t/1`, not `/directory`; no path
/// covers every one.
fn path_covers(pattern: Option<&str>, path: Option<&str>) -> bool {
    let Some(pattern) = pattern else {
        return true;
    };
    path.and_then(|p| p.strip_prefix(pattern))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn host_matches(pattern: &str, host: &str) -> bool {
    let (p, h) = (normalize_host(pattern), normalize_host(host));
    if p.is_empty() {
        return false;
    }
    if h == p {
        return true;
    }
    h.len() > p.len() && h.ends_with(&p) && h.as_bytes()[h.len() - p.len() - 1] == b'.'
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: CategoryId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Bundle schema 1: read as a copy of this template (ADR 0035). The
    /// core converts it when it applies a bundle or opens a database, so a
    /// stored category never keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The template this category was copied from. Provenance only: it
    /// never changes what the category matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Other categories this one contains.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<CategoryId>,
    #[serde(default)]
    pub matchers: Vec<Matcher>,
    /// What this category leaves out, from its matchers and its includes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<Matcher>,
}

/// All categories of a scope, by id.
pub type Categories = BTreeMap<CategoryId, Category>;

/// Whether category `id` matches `target`: one of its matchers or included
/// categories does, and none of its excludes. An unknown id matches nothing;
/// a cycle (only possible while waiting changes apply) is cut where it
/// closes.
pub fn matches(cats: &Categories, id: &CategoryId, target: &Target) -> bool {
    fn go<'a>(
        cats: &'a Categories,
        id: &'a CategoryId,
        t: &Target,
        stack: &mut Vec<&'a CategoryId>,
    ) -> bool {
        let Some(c) = cats.get(id) else {
            return false;
        };
        if stack.contains(&id) || c.excludes.iter().any(|m| m.matches(t)) {
            return false;
        }
        if c.matchers.iter().any(|m| m.matches(t)) {
            return true;
        }
        stack.push(id);
        let found = c.includes.iter().any(|i| go(cats, i, t, stack));
        stack.pop();
        found
    }
    go(cats, id, target, &mut Vec::new())
}

/// Categories reachable from `id` through includes, `id` first.
pub fn closure<'a>(cats: &'a Categories, id: &'a CategoryId) -> Vec<&'a Category> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut todo = vec![id];
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        if let Some(c) = cats.get(i) {
            out.push(c);
            todo.extend(c.includes.iter().rev());
        }
    }
    out
}

/// Every concrete target category `id` names, through its includes, its
/// excludes included: enforcers need an entry for an excluded section to
/// tell it apart from the site around it.
pub fn targets(cats: &Categories, id: &CategoryId) -> BTreeSet<Target> {
    closure(cats, id)
        .into_iter()
        .flat_map(|c| c.matchers.iter().chain(&c.excludes))
        .map(Matcher::to_target)
        .collect()
}

/// Categories that include `id`, directly or not (not `id` itself).
pub fn ancestors(cats: &Categories, id: &CategoryId) -> BTreeSet<CategoryId> {
    let mut out = BTreeSet::new();
    let mut todo = vec![id.clone()];
    while let Some(i) = todo.pop() {
        for c in cats.values().filter(|c| c.includes.contains(&i)) {
            if c.id != *id && out.insert(c.id.clone()) {
                todo.push(c.id.clone());
            }
        }
    }
    out
}

/// Includes name known categories and never loop back.
pub fn check_includes(cats: &Categories) -> Result<(), String> {
    for c in cats.values() {
        for i in &c.includes {
            if !cats.contains_key(i) {
                return Err(format!(
                    "category {}: includes unknown category {}",
                    c.id.0, i.0
                ));
            }
        }
    }
    // Depth-first search; a node met again while on the path is a cycle.
    fn visit<'a>(
        cats: &'a Categories,
        id: &'a CategoryId,
        path: &mut Vec<&'a CategoryId>,
        done: &mut BTreeSet<&'a CategoryId>,
    ) -> Result<(), String> {
        if let Some(pos) = path.iter().position(|p| *p == id) {
            let mut cycle: Vec<&str> = path[pos..].iter().map(|c| c.0.as_str()).collect();
            cycle.push(&id.0);
            return Err(format!(
                "categories include each other: {}",
                cycle.join(" → ")
            ));
        }
        if !done.insert(id) {
            return Ok(());
        }
        path.push(id);
        for i in &cats[id].includes {
            visit(cats, i, path, done)?;
        }
        path.pop();
        Ok(())
    }
    let mut done = BTreeSet::new();
    for id in cats.keys() {
        visit(cats, id, &mut Vec::new(), &mut done)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain(p: &str) -> Matcher {
        Matcher::Domain { pattern: p.into() }
    }

    fn cat(id: &str, matchers: &[&str], includes: &[&str], excludes: &[&str]) -> Category {
        Category {
            id: CategoryId::new(id),
            includes: includes.iter().map(|i| CategoryId::new(*i)).collect(),
            matchers: matchers.iter().map(|m| domain(m)).collect(),
            excludes: excludes.iter().map(|m| domain(m)).collect(),
            ..Category::default()
        }
    }

    fn map(list: Vec<Category>) -> Categories {
        list.into_iter().map(|c| (c.id.clone(), c)).collect()
    }

    #[test]
    fn domains_include_subdomains_only_on_dot_boundaries() {
        assert!(domain_matches("youtube.com", "youtube.com"));
        assert!(domain_matches("youtube.com", "M.YouTube.com."));
        assert!(domain_matches("youtube.com", "m.youtube.com/shorts/x"));
        assert!(!domain_matches("youtube.com", "notyoutube.com"));
        assert!(!domain_matches("", "youtube.com"));
    }

    #[test]
    fn paths_cover_themselves_and_below() {
        let p = "instagram.com/direct";
        assert!(domain_matches(p, "instagram.com/direct"));
        assert!(domain_matches(p, "www.instagram.com/Direct/t/1"));
        assert!(domain_matches(
            "https://instagram.com/direct/",
            "instagram.com/direct"
        ));
        assert!(!domain_matches(p, "instagram.com"));
        assert!(!domain_matches(p, "instagram.com/directory"));
        assert!(!domain_matches(p, "instagram.com/reels/direct"));
        assert!(!domain_matches(p, "notinstagram.com/direct"));
    }

    #[test]
    fn matchers_only_match_their_kind() {
        let app = Matcher::AppId {
            pattern: "com.Instagram.android".into(),
        };
        assert!(app.matches(&Target::app("com.instagram.android")));
        assert!(!app.matches(&Target::domain("instagram.com")));
        let social = Category {
            id: CategoryId::new("social"),
            matchers: vec![app, domain("instagram.com")],
            ..Category::default()
        };
        let cats = map(vec![social]);
        let id = CategoryId::new("social");
        assert!(matches(&cats, &id, &Target::domain("www.instagram.com")));
        assert!(!matches(&cats, &id, &Target::app("com.apple.Safari")));
        assert!(!matches(
            &cats,
            &CategoryId::new("nope"),
            &Target::domain("instagram.com")
        ));
    }

    #[test]
    fn includes_and_excludes() {
        let cats = map(vec![
            cat("instagram", &["instagram.com"], &[], &[]),
            cat("messages", &["instagram.com/direct"], &[], &[]),
            cat("feed", &[], &["instagram"], &["instagram.com/direct"]),
            cat("social", &["x.com"], &["feed", "messages"], &[]),
        ]);
        let m = |id: &str, site: &str| matches(&cats, &CategoryId::new(id), &Target::domain(site));
        assert!(m("feed", "www.instagram.com/reels"));
        assert!(!m("feed", "www.instagram.com/direct/t/1"));
        assert!(m("messages", "www.instagram.com/direct/t/1"));
        // Social includes both: the feed's exclusion only applies to the feed.
        assert!(m("social", "instagram.com/direct"));
        assert!(m("social", "instagram.com"));
        assert!(m("social", "x.com"));
        let targets = targets(&cats, &CategoryId::new("feed"));
        assert!(targets.contains(&Target::domain("instagram.com/direct")));
        assert_eq!(
            ancestors(&cats, &CategoryId::new("instagram")),
            ["feed", "social"].map(CategoryId::new).into()
        );
        assert!(check_includes(&cats).is_ok());
    }

    #[test]
    fn cycles_and_unknown_includes() {
        let looped = map(vec![
            cat("a", &["a.com"], &["b"], &[]),
            cat("b", &["b.com"], &["c"], &[]),
            cat("c", &[], &["a"], &[]),
        ]);
        let err = check_includes(&looped).unwrap_err();
        assert!(err.contains("a → b → c → a"), "{err}");
        // Still usable: the cycle is cut.
        let m =
            |id: &str, site: &str| matches(&looped, &CategoryId::new(id), &Target::domain(site));
        assert!(m("c", "b.com") && m("c", "a.com") && !m("c", "c.com"));
        assert_eq!(targets(&looped, &CategoryId::new("c")).len(), 2);
        let dangling = map(vec![cat("a", &[], &["gone"], &[])]);
        assert!(check_includes(&dangling).unwrap_err().contains("unknown"));
        assert!(!matches(
            &dangling,
            &CategoryId::new("a"),
            &Target::domain("gone.com")
        ));
    }
}
