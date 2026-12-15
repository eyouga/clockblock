//! Built-in category templates (`presets/categories/`, one file per topic
//! or service, gathered by `build.rs`;
//! [ADR 0035](../../docs/adr/0035-category-includes-templates-site-sections.md)).
//!
//! A template is copied into an ordinary category; nothing stays linked.
//! `preset:` in an older bundle reads as such a copy ([`to_copy`]). A
//! published version never changes: a newer one supersedes it, and pickers
//! offer only the latest ([`latest`]).

use std::collections::BTreeSet;
use std::sync::OnceLock;

use clockblock_model::category::{self, Categories, Category, CategoryId, Matcher};
use clockblock_model::target::Target;

/// The group of the topic templates; other groups are services.
pub const TOPICS: &str = "Topics";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    /// Versioned id: `clockblock/instagram@1`.
    pub preset: String,
    pub name: String,
    /// `Topics`, or the service it belongs to (`Instagram`).
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub matchers: Vec<Matcher>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<Matcher>,
}

impl Template {
    /// `clockblock/video@2` → (`clockblock/video`, 2).
    pub fn base_and_version(&self) -> (&str, u32) {
        match self.preset.rsplit_once('@') {
            Some((b, v)) => (b, v.parse().unwrap_or(0)),
            None => (&self.preset, 0),
        }
    }

    /// The template as a stand-alone category, to match targets with it.
    fn as_category(&self) -> Category {
        Category {
            id: CategoryId::new("template"),
            matchers: self.matchers.clone(),
            excludes: self.excludes.clone(),
            ..Category::default()
        }
    }

    pub fn matches(&self, t: &Target) -> bool {
        let c = self.as_category();
        let cats: Categories = [(c.id.clone(), c.clone())].into();
        category::matches(&cats, &c.id, t)
    }
}

const SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/categories.yaml"));

/// Every template, superseded versions included (they still read).
pub fn all() -> &'static [Template] {
    static TEMPLATES: OnceLock<Vec<Template>> = OnceLock::new();
    TEMPLATES.get_or_init(|| {
        serde_yaml_ng::from_str(SOURCE).expect("built-in templates are valid (tested)")
    })
}

/// The latest version of each template, in file order: what pickers offer.
pub fn latest() -> &'static [&'static Template] {
    static LATEST: OnceLock<Vec<&'static Template>> = OnceLock::new();
    LATEST.get_or_init(|| {
        let newest = |t: &Template| {
            let (base, v) = t.base_and_version();
            all()
                .iter()
                .all(|o| o.base_and_version().0 != base || o.base_and_version().1 <= v)
        };
        all().iter().filter(|t| newest(t)).collect()
    })
}

pub fn get(id: &str) -> Option<&'static Template> {
    all().iter().find(|p| p.preset == id)
}

fn merged(a: &[Matcher], b: &[Matcher]) -> Vec<Matcher> {
    let mut seen = BTreeSet::new();
    a.iter()
        .chain(b)
        .filter(|m| seen.insert((*m).clone()))
        .cloned()
        .collect()
}

/// A category that names a `preset` (bundle schema 1) as the copy it
/// stands for: the template's matchers and excludes first, then its own,
/// with `template` recording where they came from. Anything else is
/// returned as is. What the category matches does not change.
pub fn to_copy(c: &Category) -> Result<Category, String> {
    let Some(id) = &c.preset else {
        return Ok(c.clone());
    };
    let p = get(id).ok_or_else(|| {
        let known: Vec<&str> = all().iter().map(|p| p.preset.as_str()).collect();
        format!(
            "category {}: unknown template {id:?} (available: {})",
            c.id.0,
            known.join(", ")
        )
    })?;
    Ok(Category {
        name: if c.name.is_empty() {
            p.name.clone()
        } else {
            c.name.clone()
        },
        preset: None,
        template: c.template.clone().or_else(|| Some(id.clone())),
        matchers: merged(&p.matchers, &c.matchers),
        excludes: merged(&p.excludes, &c.excludes),
        ..c.clone()
    })
}

/// Service templates (not topics) that contain one of `targets`, in file
/// order: a service's whole template comes before its sections.
pub fn suggest(targets: &[Target]) -> Vec<&'static Template> {
    latest()
        .iter()
        .copied()
        .filter(|p| p.group != TOPICS && targets.iter().any(|t| p.matches(t)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_parse_and_are_unique() {
        let ids: BTreeSet<&str> = all().iter().map(|p| p.preset.as_str()).collect();
        assert_eq!(ids.len(), all().len());
        assert!(ids.contains("clockblock/social@1"));
        assert!(ids.contains("clockblock/instagram@1"));
        for p in all() {
            assert!(!p.group.is_empty() && !p.name.is_empty(), "{}", p.preset);
            assert!(
                p.preset.starts_with("clockblock/") && p.base_and_version().1 >= 1,
                "{}: ids look like clockblock/name@1",
                p.preset
            );
            for m in p.matchers.iter().chain(&p.excludes) {
                if let Matcher::Domain { pattern } = m {
                    assert_eq!(
                        pattern,
                        &clockblock_model::target::normalize_site(pattern),
                        "{}: write sites as example.com/path",
                        p.preset
                    );
                }
            }
            let m: BTreeSet<&Matcher> = p.matchers.iter().chain(&p.excludes).collect();
            assert_eq!(
                m.len(),
                p.matchers.len() + p.excludes.len(),
                "duplicate matcher in {}",
                p.preset
            );
            for x in &p.excludes {
                // An exclude must cut something out of the template.
                assert!(
                    p.matchers.iter().any(|m| m.matches(&x.to_target())),
                    "{}: {x:?} excludes nothing",
                    p.preset
                );
            }
        }
    }

    #[test]
    fn pickers_offer_the_latest_versions_described() {
        let latest = latest();
        assert!(latest.iter().any(|t| t.preset == "clockblock/video@2"));
        assert!(!latest.iter().any(|t| t.preset == "clockblock/video@1"));
        // Superseded versions still read, for categories copied from them.
        assert!(get("clockblock/video@1").is_some());
        for t in latest {
            assert!(
                !t.description.is_empty(),
                "{}: describe what it covers",
                t.preset
            );
        }
    }

    /// The layout `presets/categories/README.md` describes.
    #[test]
    fn files_follow_the_layout() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("presets/categories");
        let read = |p: &std::path::Path| -> Vec<Template> {
            serde_yaml_ng::from_str(&std::fs::read_to_string(p).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
        };
        for sub in ["topics", "services"] {
            for f in std::fs::read_dir(root.join(sub)).unwrap() {
                let f = f.unwrap().path();
                let ts = read(&f);
                assert!(!ts.is_empty(), "{}: empty", f.display());
                for t in &ts {
                    if sub == "topics" {
                        assert_eq!(t.group, TOPICS, "{}: {}", f.display(), t.preset);
                    } else {
                        assert_eq!(
                            t.group,
                            ts[0].group,
                            "{}: one service per file",
                            f.display()
                        );
                        assert_ne!(t.group, TOPICS, "{}: topics go in topics/", f.display());
                    }
                }
            }
        }
        for t in read(&root.join("retired.yaml")) {
            let (base, v) = t.base_and_version();
            assert!(
                latest()
                    .iter()
                    .any(|n| n.base_and_version() > (base, v) && n.base_and_version().0 == base),
                "{}: retired, but no newer version",
                t.preset
            );
        }
    }

    #[test]
    fn presets_read_as_copies() {
        let c = Category {
            id: CategoryId::new("social"),
            preset: Some("clockblock/social@1".into()),
            matchers: vec![
                Matcher::Domain {
                    pattern: "lobste.rs".into(),
                },
                Matcher::Domain {
                    pattern: "reddit.com".into(),
                },
            ],
            ..Category::default()
        };
        let e = to_copy(&c).unwrap();
        assert_eq!(e.name, "Social");
        assert_eq!(e.preset, None);
        assert_eq!(e.template.as_deref(), Some("clockblock/social@1"));
        assert!(e.matchers.contains(&Matcher::Domain {
            pattern: "lobste.rs".into()
        }));
        assert_eq!(
            e.matchers.len(),
            get("clockblock/social@1").unwrap().matchers.len() + 1
        );
        assert_eq!(to_copy(&e).unwrap(), e, "a copy stays as it is");
        let bad = Category {
            preset: Some("clockblock/social@99".into()),
            ..c
        };
        assert!(to_copy(&bad).unwrap_err().contains("available"));
    }

    #[test]
    fn suggestions_are_services() {
        let names =
            |t: Target| -> Vec<&str> { suggest(&[t]).iter().map(|p| p.preset.as_str()).collect() };
        assert_eq!(
            names(Target::app("com.instagram.android")),
            [
                "clockblock/instagram@1",
                "clockblock/instagram-except-messages@1"
            ]
        );
        assert_eq!(
            names(Target::domain("www.instagram.com/direct/t/1")),
            ["clockblock/instagram@1", "clockblock/instagram-messages@1"]
        );
        assert!(names(Target::domain("lobste.rs")).is_empty());
    }
}
