//! Built-in category presets (`presets/categories.yaml`).

use std::collections::BTreeSet;
use std::sync::OnceLock;

use clockblock_model::category::{Category, Matcher};

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub preset: String,
    pub name: String,
    pub matchers: Vec<Matcher>,
}

const SOURCE: &str = include_str!("../presets/categories.yaml");

pub fn all() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        serde_yaml_ng::from_str(SOURCE).expect("built-in presets are valid (tested)")
    })
}

pub fn get(name: &str) -> Option<&'static Preset> {
    all().iter().find(|p| p.preset == name)
}

/// The category with its preset's matchers added (deduplicated, preset
/// first). The `preset` field is kept so exports stay short.
pub fn expand(c: &Category) -> Result<Category, String> {
    let Some(name) = &c.preset else {
        return Ok(c.clone());
    };
    let p = get(name).ok_or_else(|| {
        let known: Vec<&str> = all().iter().map(|p| p.preset.as_str()).collect();
        format!(
            "category {}: unknown preset {name:?} (available: {})",
            c.id.0,
            known.join(", ")
        )
    })?;
    let mut seen = BTreeSet::new();
    let matchers = p
        .matchers
        .iter()
        .chain(&c.matchers)
        .filter(|m| seen.insert((*m).clone()))
        .cloned()
        .collect();
    Ok(Category {
        name: if c.name.is_empty() {
            p.name.clone()
        } else {
            c.name.clone()
        },
        matchers,
        ..c.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clockblock_model::category::CategoryId;
    use clockblock_model::target::Target;

    #[test]
    fn presets_parse_and_are_unique() {
        let names: BTreeSet<&str> = all().iter().map(|p| p.preset.as_str()).collect();
        assert_eq!(names.len(), all().len());
        assert!(names.contains("clockblock/social@1"));
        for p in all() {
            let m: BTreeSet<&Matcher> = p.matchers.iter().collect();
            assert_eq!(
                m.len(),
                p.matchers.len(),
                "duplicate matcher in {}",
                p.preset
            );
        }
    }

    #[test]
    fn expansion_adds_preset_matchers() {
        let c = Category {
            id: CategoryId::new("social"),
            name: String::new(),
            preset: Some("clockblock/social@1".into()),
            matchers: vec![
                Matcher::Domain {
                    pattern: "lobste.rs".into(),
                },
                Matcher::Domain {
                    pattern: "reddit.com".into(),
                },
            ],
        };
        let e = expand(&c).unwrap();
        assert_eq!(e.name, "Social");
        assert!(e.matches(&Target::domain("old.reddit.com")));
        assert!(e.matches(&Target::domain("lobste.rs")));
        assert_eq!(
            e.matchers.len(),
            get("clockblock/social@1").unwrap().matchers.len() + 1
        );
        let bad = Category {
            preset: Some("clockblock/social@99".into()),
            ..c
        };
        assert!(expand(&bad).unwrap_err().contains("available"));
    }
}
