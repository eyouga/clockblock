//! Typed identifiers.

use uuid::Uuid;

macro_rules! id {
    ($name:ident) => {
        #[derive(
            Debug,
            Clone,
            Copy,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn random() -> Self {
                Self(Uuid::new_v4())
            }
        }
    };
}

id!(UserId);
id!(CircleId);
id!(DeviceId);
id!(GrantId);
// LineageId: stable identity of a rule across edits (docs/rules.md §6.5).
id!(LineageId);
