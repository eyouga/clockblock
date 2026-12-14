//! Built-in category templates (`presets/categories.yaml`,
//! [ADR 0035](../../docs/adr/0035-category-includes-templates-site-sections.md)).
//!
//! A template is copied into an ordinary category; nothing stays linked.
//! `preset:` in an older bundle reads as such a copy ([`to_copy`]).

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

const SOURCE: &str = include_str!("../presets/categories.yaml");

pub fn all() -> &'static [Template] {
    static TEMPLATES: OnceLock<Vec<Template>> = OnceLock::new();
    TEMPLATES.get_or_init(|| {
        serde_yaml_ng::from_str(SOURCE).expect("built-in templates are valid (tested)")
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
    all()
        .iter()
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
