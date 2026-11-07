//! Circles, memberships, grants and effective permissions.
//!
//! Implements [docs/permissions.md](../../docs/permissions.md) §6.
//! Pure and order-independent: the result never depends on the order of the
//! grants or memberships in the snapshot.

use std::collections::{BTreeMap, HashMap};

use crate::ids::{CircleId, DeviceId, GrantId, UserId};

// ---------------------------------------------------------------------------
// Permissions
// ---------------------------------------------------------------------------

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    ViewUsage,
    ViewDetails,
    TightenRules,
    LoosenRules,
    ApproveRequests,
    ReceiveAlerts,
    ManageDevices,
    ForgiveDebt,
    DecideDataOnRemoval,
    /// Guardianship of one child. Only effective in circles where the
    /// subject is locked; never in an incoming cap.
    Guardian,
    /// Circle-level.
    ManageRules,
    /// Circle-level.
    ManageSettings,
    /// Circle-level.
    ManageMembers,
    /// Circle-level.
    ManageGrants,
}

impl Permission {
    pub const ALL: [Permission; 14] = [
        Permission::ViewUsage,
        Permission::ViewDetails,
        Permission::TightenRules,
        Permission::LoosenRules,
        Permission::ApproveRequests,
        Permission::ReceiveAlerts,
        Permission::ManageDevices,
        Permission::ForgiveDebt,
        Permission::DecideDataOnRemoval,
        Permission::Guardian,
        Permission::ManageRules,
        Permission::ManageSettings,
        Permission::ManageMembers,
        Permission::ManageGrants,
    ];

    /// Permissions that only make sense with a circle as subject.
    pub fn is_circle_level(self) -> bool {
        matches!(
            self,
            Permission::ManageRules
                | Permission::ManageSettings
                | Permission::ManageMembers
                | Permission::ManageGrants
        )
    }

    fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// Bit set of [`Permission`]s. Serialised as a list of names.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PermissionSet(u16);

impl PermissionSet {
    pub const EMPTY: PermissionSet = PermissionSet(0);

    pub fn all() -> Self {
        Self::of(&Permission::ALL)
    }

    pub fn of(perms: &[Permission]) -> Self {
        PermissionSet(perms.iter().fold(0, |acc, p| acc | p.bit()))
    }

    pub fn contains(self, p: Permission) -> bool {
        self.0 & p.bit() != 0
    }

    pub fn union(self, other: Self) -> Self {
        PermissionSet(self.0 | other.0)
    }

    pub fn intersection(self, other: Self) -> Self {
        PermissionSet(self.0 & other.0)
    }

    pub fn is_subset_of(self, other: Self) -> bool {
        self.0 & !other.0 == 0
    }

    pub fn without(self, p: Permission) -> Self {
        PermissionSet(self.0 & !p.bit())
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Permission> {
        Permission::ALL
            .into_iter()
            .filter(move |p| self.contains(*p))
    }
}

impl std::fmt::Debug for PermissionSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

impl serde::Serialize for PermissionSet {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter())
    }
}

impl<'de> serde::Deserialize<'de> for PermissionSet {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Vec::<Permission>::deserialize(d)?;
        Ok(PermissionSet::of(&v))
    }
}

/// Default incoming cap for managed users when no guardian set one
/// ([permissions.md §4](../../docs/permissions.md#incoming-cap)).
pub fn default_incoming_cap() -> PermissionSet {
    PermissionSet::of(&[
        Permission::ViewUsage,
        Permission::TightenRules,
        Permission::ReceiveAlerts,
    ])
}

// ---------------------------------------------------------------------------
// Directory snapshot
// ---------------------------------------------------------------------------

/// Account flags ([permissions.md §5](../../docs/permissions.md#5-minors-and-managed-accounts)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Account {
    /// Protective caps in every circle where the user isn't locked.
    pub minor: bool,
    /// Has guardians. Implies `minor`.
    pub managed: bool,
}

impl Account {
    pub const ADULT: Account = Account {
        minor: false,
        managed: false,
    };
    pub const MINOR: Account = Account {
        minor: true,
        managed: false,
    };
    pub const MANAGED: Account = Account {
        minor: true,
        managed: true,
    };

    pub fn is_minor(self) -> bool {
        self.minor || self.managed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lock {
    Open,
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MembershipStatus {
    Invited,
    PendingApproval,
    Active,
    /// Exit started, cooldown running. Still counts until it takes effect.
    Leaving,
}

impl MembershipStatus {
    pub fn is_effective(self) -> bool {
        matches!(self, MembershipStatus::Active | MembershipStatus::Leaving)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Membership {
    pub lock: Lock,
    pub status: MembershipStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum Subject {
    User(UserId),
    Device(DeviceId),
    /// Every current member of the circle **except the grantee**: self
    /// permissions only ever come from the self-grant.
    Circle(CircleId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantStatus {
    /// Waiting for the subject's consent (self-managed subjects).
    Proposed,
    Active,
    /// Revocation started, cooldown running. Still counts until it takes effect.
    Revoking,
    Revoked,
}

impl GrantStatus {
    pub fn is_effective(self) -> bool {
        matches!(self, GrantStatus::Active | GrantStatus::Revoking)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Grant {
    pub id: GrantId,
    pub circle: CircleId,
    pub grantee: UserId,
    pub subject: Subject,
    pub permissions: PermissionSet,
    pub status: GrantStatus,
}

/// A reduction of a user's self-grant. While the source membership is
/// effective, these permissions are removed from what the user holds over
/// themselves ([permissions.md §3](../../docs/permissions.md#3-the-self-grant)).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelfGrantReduction {
    pub user: UserId,
    /// `None` = personal reduction (the user reduced it themselves).
    pub circle: Option<CircleId>,
    pub permissions: PermissionSet,
    /// `false` while proposed (adult has not consented yet).
    pub accepted: bool,
}

/// Everything the evaluator needs. Built by the server's `directory` module;
/// the client core receives the parts relevant to its user.
#[derive(Debug, Clone, Default)]
pub struct Directory {
    pub accounts: HashMap<UserId, Account>,
    pub memberships: HashMap<(CircleId, UserId), Membership>,
    pub device_owner: HashMap<DeviceId, UserId>,
    pub grants: Vec<Grant>,
    pub reductions: Vec<SelfGrantReduction>,
    /// One cap per managed user. Missing = [`default_incoming_cap`].
    pub incoming_caps: HashMap<UserId, PermissionSet>,
}

/// Scope that owns a rule or setting. Rule-changing permissions are checked
/// **through the owner** only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum Owner {
    Personal(UserId),
    Circle(CircleId),
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

/// Where a permission came from, for "why can X do this" views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    SelfGrant,
    Grant { circle: CircleId, grant: GrantId },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effective {
    pub permissions: PermissionSet,
    /// Sorted, so the result is independent of input order.
    pub sources: BTreeMap<Permission, Vec<Source>>,
}

impl Effective {
    pub fn has(&self, p: Permission) -> bool {
        self.permissions.contains(p)
    }

    fn add(&mut self, perms: PermissionSet, source: Source) {
        self.permissions = self.permissions.union(perms);
        for p in perms.iter() {
            let v = self.sources.entry(p).or_default();
            if let Err(i) = v.binary_search(&source) {
                v.insert(i, source);
            }
        }
    }

    fn merge(&mut self, other: Effective) {
        for (p, srcs) in other.sources {
            for s in srcs {
                self.add(PermissionSet::of(&[p]), s);
            }
        }
    }
}

impl Directory {
    pub fn account(&self, user: UserId) -> Account {
        self.accounts.get(&user).copied().unwrap_or_default()
    }

    fn is_locked(&self, circle: CircleId, user: UserId) -> bool {
        self.membership(circle, user)
            .is_some_and(|m| m.lock == Lock::Locked)
    }

    fn membership(&self, circle: CircleId, user: UserId) -> Option<Membership> {
        self.memberships
            .get(&(circle, user))
            .copied()
            .filter(|m| m.status.is_effective())
    }

    pub fn is_member(&self, circle: CircleId, user: UserId) -> bool {
        self.membership(circle, user).is_some()
    }

    fn circles_of(&self, user: UserId) -> impl Iterator<Item = CircleId> + '_ {
        self.memberships
            .iter()
            .filter_map(move |(&(c, u), m)| (u == user && m.status.is_effective()).then_some(c))
    }

    /// Circles where `user`'s membership is locked.
    pub fn managing_circles(&self, user: UserId) -> impl Iterator<Item = CircleId> + '_ {
        self.memberships.iter().filter_map(move |(&(c, u), m)| {
            (u == user && m.lock == Lock::Locked && m.status.is_effective()).then_some(c)
        })
    }

    /// Maximum permissions anyone can get over `subject` through `circle`.
    /// `guardian` is only ever possible where the subject is locked.
    pub fn cap(&self, subject: UserId, circle: CircleId) -> PermissionSet {
        if self.is_locked(circle, subject) {
            return PermissionSet::all();
        }
        let base = if self.account(subject).is_minor() {
            self.incoming_caps
                .get(&subject)
                .copied()
                .unwrap_or_else(default_incoming_cap)
        } else {
            PermissionSet::all()
        };
        base.without(Permission::Guardian)
    }

    /// What `user` holds over themselves: everything user-level, minus
    /// accepted reductions from circles they are effectively in and personal
    /// reductions. Leaving a circle lifts its reductions automatically.
    pub fn self_grant(&self, user: UserId) -> PermissionSet {
        let removed = self
            .reductions
            .iter()
            .filter(|r| r.user == user && r.accepted)
            .filter(|r| r.circle.is_none_or(|c| self.is_member(c, user)))
            .fold(PermissionSet::EMPTY, |acc, r| acc.union(r.permissions));
        PermissionSet(user_level(PermissionSet::all()).0 & !removed.0).without(Permission::Guardian)
    }

    /// Permissions `grantee` holds over `subject` **through one owner**.
    /// Use for tighten/loosen/approve/forgive checks on rules and settings.
    pub fn through(&self, grantee: UserId, subject: UserId, owner: Owner) -> Effective {
        self.through_inner(grantee, subject, owner, None)
    }

    /// Union over every owner. Use for visibility, alerts and devices.
    pub fn merged(&self, grantee: UserId, subject: UserId) -> Effective {
        let mut out = self.through(grantee, subject, Owner::Personal(subject));
        for c in self.circles_of(subject) {
            out.merge(self.through(grantee, subject, Owner::Circle(c)));
        }
        out
    }

    /// Like [`Self::through`] for one device: grants over its owner plus grants
    /// naming that device.
    pub fn through_device(&self, grantee: UserId, device: DeviceId, owner: Owner) -> Effective {
        match self.device_owner.get(&device) {
            Some(&u) => self.through_inner(grantee, u, owner, Some(device)),
            None => Effective::default(),
        }
    }

    pub fn merged_device(&self, grantee: UserId, device: DeviceId) -> Effective {
        let Some(&u) = self.device_owner.get(&device) else {
            return Effective::default();
        };
        let mut out = self.through_device(grantee, device, Owner::Personal(u));
        for c in self.circles_of(u) {
            out.merge(self.through_device(grantee, device, Owner::Circle(c)));
        }
        out
    }

    fn through_inner(
        &self,
        grantee: UserId,
        subject: UserId,
        owner: Owner,
        device: Option<DeviceId>,
    ) -> Effective {
        let mut out = Effective::default();
        match owner {
            Owner::Personal(u) => {
                if u == subject && grantee == subject {
                    out.add(self.self_grant(subject), Source::SelfGrant);
                }
            }
            Owner::Circle(c) => {
                if grantee == subject || !self.is_member(c, grantee) || !self.is_member(c, subject)
                {
                    return out; // self permissions only via the self-grant
                }
                let cap = self.cap(subject, c);
                for g in self
                    .grants
                    .iter()
                    .filter(|g| g.grantee == grantee && g.circle == c && g.status.is_effective())
                {
                    let covers = match g.subject {
                        Subject::User(u) => u == subject,
                        Subject::Circle(sc) => sc == c,
                        Subject::Device(d) => Some(d) == device,
                    };
                    if covers {
                        out.add(
                            user_level(g.permissions).intersection(cap),
                            Source::Grant {
                                circle: c,
                                grant: g.id,
                            },
                        );
                    }
                }
            }
        }
        out
    }

    /// Circle-level permissions (`manage_*`) `user` holds in `circle`.
    pub fn in_circle(&self, user: UserId, circle: CircleId) -> Effective {
        let mut out = Effective::default();
        if !self.is_member(circle, user) {
            return out;
        }
        for g in self.grants.iter().filter(|g| {
            g.grantee == user
                && g.status.is_effective()
                && g.circle == circle
                && g.subject == Subject::Circle(circle)
        }) {
            out.add(
                circle_level(g.permissions),
                Source::Grant {
                    circle,
                    grant: g.id,
                },
            );
        }
        out
    }

    /// Guardians of a child: holders of an effective `guardian` grant over
    /// them in a circle where they are locked. Sorted, deduplicated.
    pub fn guardians_of(&self, user: UserId) -> Vec<UserId> {
        let mut out: Vec<UserId> = self
            .managing_circles(user)
            .flat_map(|c| {
                self.memberships
                    .keys()
                    .filter(move |(mc, _)| *mc == c)
                    .map(move |&(_, u)| (c, u))
            })
            .filter(|&(c, u)| {
                self.through(u, user, Owner::Circle(c))
                    .has(Permission::Guardian)
            })
            .map(|(_, u)| u)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Whether `actor` may lock `subject`'s membership in `circle`: only a
    /// guardian of a managed subject, both being members of that circle
    /// (admins are checked by the caller). Nobody becomes a guardian by
    /// locking, because `guardian` itself is needed.
    pub fn can_lock(&self, actor: UserId, subject: UserId, circle: CircleId) -> bool {
        self.account(subject).managed
            && self.guardians_of(subject).contains(&actor)
            && self.is_member(circle, actor)
            && self.is_member(circle, subject)
    }

    /// Whether `actor` may propose a grant (or an increase) giving `perms`
    /// over `subject` in `circle`. Needs `manage_grants` there. For a
    /// subject without guardians the grant stays `proposed` until they consent, so
    /// their consent is the authority. For a managed subject (no consent),
    /// `actor` can never give more than they hold over them in that circle.
    pub fn can_grant(
        &self,
        actor: UserId,
        subject: UserId,
        circle: CircleId,
        perms: PermissionSet,
    ) -> bool {
        if !self.in_circle(actor, circle).has(Permission::ManageGrants) {
            return false;
        }
        if self.account(subject).managed {
            user_level(perms).is_subset_of(
                self.through(actor, subject, Owner::Circle(circle))
                    .permissions,
            )
        } else {
            true
        }
    }
}

fn circle_level_all() -> PermissionSet {
    PermissionSet::of(&[
        Permission::ManageRules,
        Permission::ManageSettings,
        Permission::ManageMembers,
        Permission::ManageGrants,
    ])
}

fn user_level(p: PermissionSet) -> PermissionSet {
    PermissionSet(p.0 & !circle_level_all().0)
}

fn circle_level(p: PermissionSet) -> PermissionSet {
    p.intersection(circle_level_all())
}

#[cfg(test)]
mod tests;
