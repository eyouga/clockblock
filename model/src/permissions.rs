//! Circles, memberships, grants and effective permissions.
//!
//! Implements [docs/permissions.md](../../docs/permissions.md) §7.
//! Pure and order-independent: the result never depends on the order of the
//! grants or memberships in the snapshot.

use std::collections::{BTreeMap, HashMap, HashSet};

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
    /// Unknown names are ignored: a newer server may send permissions an
    /// older client doesn't know, and new permissions default to not granted.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::IntoDeserializer;
        let names = Vec::<String>::deserialize(d)?;
        let known: Vec<Permission> = names
            .into_iter()
            .filter_map(|n| {
                let de: serde::de::value::StringDeserializer<serde::de::value::Error> =
                    n.into_deserializer();
                Permission::deserialize(de).ok()
            })
            .collect();
        Ok(PermissionSet::of(&known))
    }
}

/// Default incoming cap for minors when no guardian set one
/// ([permissions.md §5](../../docs/permissions.md#incoming-cap)).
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

/// Stored account flags ([permissions.md §5](../../docs/permissions.md#5-minors-and-managed-accounts)).
///
/// `managed` is not stored: it is derived from guardianship grants, see
/// [`Directory::is_managed`] ([ADR 0027](../../docs/adr/0027-derived-managed-and-own-guardianship.md)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Account {
    /// Protective caps in every circle where the user isn't locked. Every
    /// path that makes an account managed sets it, so it stays set when the
    /// last guardian goes.
    pub minor: bool,
}

impl Account {
    pub const ADULT: Account = Account { minor: false };
    pub const MINOR: Account = Account { minor: true };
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
    /// Set only by the guardianship flows. `guardian` in any other grant is
    /// ignored ([ADR 0026](../../docs/adr/0026-guardian-permission-and-minor-accounts.md)).
    pub guardianship: bool,
    /// `Proposed` until the grantee accepts. Subject consent is separate
    /// ([`Directory::acceptances`]).
    pub status: GrantStatus,
}

/// Permissions a circle may remove from a member's self-grant
/// ([permissions.md §3](../../docs/permissions.md#3-the-self-grant)).
/// Everything else over yourself, in particular control of your personal
/// rules, can never be reduced.
pub fn reducible_self_permissions() -> PermissionSet {
    PermissionSet::of(&[
        Permission::ManageDevices,
        Permission::DecideDataOnRemoval,
        Permission::ReceiveAlerts,
    ])
}

/// A circle's reduction of a member's self-grant, effective only while the
/// member is effectively in that circle.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelfGrantReduction {
    pub user: UserId,
    pub circle: CircleId,
    pub permissions: PermissionSet,
    /// Adults must accept. Ignored for managed users (guardians set it).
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
    /// Per-subject consent: (grant, subject user). Needed for every subject
    /// without guardians, including each member under a circle-wide grant.
    pub acceptances: HashSet<(GrantId, UserId)>,
    pub reductions: Vec<SelfGrantReduction>,
    /// One cap per minor. Missing = [`default_incoming_cap`].
    pub incoming_caps: HashMap<UserId, PermissionSet>,
}

/// Scope that owns a rule or setting. Rule-changing permissions are checked
/// **through the owner** only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum Owner {
    /// Instance rules: admins only, checked by the caller.
    Instance,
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

    fn membership(&self, circle: CircleId, user: UserId) -> Option<Membership> {
        self.memberships
            .get(&(circle, user))
            .copied()
            .filter(|m| m.status.is_effective())
    }

    pub fn is_member(&self, circle: CircleId, user: UserId) -> bool {
        self.membership(circle, user).is_some()
    }

    /// A lock only has effect on a managed account.
    pub fn is_locked(&self, circle: CircleId, user: UserId) -> bool {
        self.lock_stored(circle, user) && self.is_managed(user)
    }

    /// The stored lock of an effective membership, whether or not it has
    /// effect.
    fn lock_stored(&self, circle: CircleId, user: UserId) -> bool {
        self.membership(circle, user)
            .is_some_and(|m| m.lock == Lock::Locked)
    }

    /// Whether `g` makes its grantee a guardian of its subject: an effective
    /// guardianship grant carrying `guardian`, over one minor locked in the
    /// grant's circle, held by an adult who is a member there.
    ///
    /// Reads only stored flags and locks, never [`Self::is_managed`], so the
    /// derivation can't recurse (two adults can't be each other's guardians
    /// in a loop).
    fn is_anchor(&self, g: &Grant) -> bool {
        let Subject::User(child) = g.subject else {
            return false;
        };
        g.guardianship
            && g.status.is_effective()
            && g.permissions.contains(Permission::Guardian)
            && self.account(child).minor
            && !self.account(g.grantee).minor
            && self.is_member(g.circle, g.grantee)
            && self.lock_stored(g.circle, child)
    }

    /// Guardianship grants that currently count over `child`.
    fn anchors(&self, child: UserId) -> impl Iterator<Item = &Grant> + '_ {
        self.grants
            .iter()
            .filter(move |g| g.subject == Subject::User(child) && self.is_anchor(g))
    }

    /// Managed = has at least one guardian. Derived, never stored
    /// ([ADR 0027](../../docs/adr/0027-derived-managed-and-own-guardianship.md)):
    /// when the last guardianship ends, by any path, the account is an
    /// unguarded minor.
    pub fn is_managed(&self, user: UserId) -> bool {
        self.anchors(user).next().is_some()
    }

    fn circles_of(&self, user: UserId) -> impl Iterator<Item = CircleId> + '_ {
        self.memberships
            .iter()
            .filter_map(move |(&(c, u), m)| (u == user && m.status.is_effective()).then_some(c))
    }

    fn members_of(&self, circle: CircleId) -> impl Iterator<Item = UserId> + '_ {
        self.memberships
            .iter()
            .filter_map(move |(&(c, u), m)| (c == circle && m.status.is_effective()).then_some(u))
    }

    /// Circles where `user` is locked (empty unless managed).
    pub fn managing_circles(&self, user: UserId) -> impl Iterator<Item = CircleId> + '_ {
        self.circles_of(user)
            .filter(move |&c| self.is_locked(c, user))
    }

    /// Maximum permissions anyone can get over `subject` through `circle`.
    pub fn cap(&self, subject: UserId, circle: CircleId) -> PermissionSet {
        if self.is_locked(circle, subject) || !self.account(subject).minor {
            return PermissionSet::all();
        }
        self.incoming_caps
            .get(&subject)
            .copied()
            .unwrap_or_else(default_incoming_cap)
    }

    /// What `user` holds over themselves.
    pub fn self_grant(&self, user: UserId) -> PermissionSet {
        let managed = self.is_managed(user);
        let removed = self
            .reductions
            .iter()
            .filter(|r| r.user == user && self.is_member(r.circle, user))
            .filter(|r| {
                if managed {
                    self.is_locked(r.circle, user)
                } else {
                    r.accepted
                }
            })
            .fold(PermissionSet::EMPTY, |acc, r| acc.union(r.permissions))
            .intersection(reducible_self_permissions());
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

    fn consented(&self, g: &Grant, subject: UserId) -> bool {
        self.is_managed(subject) || self.acceptances.contains(&(g.id, subject))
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
            Owner::Instance => {}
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
                    if !covers || !self.consented(g, subject) {
                        continue;
                    }
                    let mut perms = user_level(g.permissions).intersection(cap);
                    if !self.is_anchor(g) {
                        perms = perms.without(Permission::Guardian);
                    }
                    out.add(
                        perms,
                        Source::Grant {
                            circle: c,
                            grant: g.id,
                        },
                    );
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

    /// Guardians of a child: grantees of an effective guardianship grant over
    /// them in a circle where they are locked. Sorted, deduplicated.
    pub fn guardians_of(&self, user: UserId) -> Vec<UserId> {
        let mut out: Vec<UserId> = self.anchors(user).map(|g| g.grantee).collect();
        out.sort();
        out.dedup();
        out
    }

    fn is_guardian_in(&self, actor: UserId, child: UserId, circle: CircleId) -> bool {
        self.anchors(child)
            .any(|g| g.grantee == actor && g.circle == circle)
    }

    /// Guardians of `child` who would stop being guardians if `child` lost
    /// their lock or membership in `circle`: those with no counting
    /// guardianship grant in any other circle. Sorted, deduplicated.
    fn guardians_losing(&self, child: UserId, circle: CircleId) -> Vec<UserId> {
        let elsewhere: HashSet<UserId> = self
            .anchors(child)
            .filter(|g| g.circle != circle)
            .map(|g| g.grantee)
            .collect();
        self.guardians_of(child)
            .into_iter()
            .filter(|u| !elsewhere.contains(u))
            .collect()
    }

    /// Nobody ends someone else's guardianship
    /// ([ADR 0027](../../docs/adr/0027-derived-managed-and-own-guardianship.md)):
    /// true if the only guardian who would lose guardianship by `child`
    /// losing `circle` is `actor` themself (or nobody).
    fn ends_only_own_guardianship(&self, actor: UserId, child: UserId, circle: CircleId) -> bool {
        self.guardians_losing(child, circle)
            .iter()
            .all(|&g| g == actor)
    }

    /// Whether `actor` may lock `subject`'s membership in `circle`: only a
    /// guardian of a managed subject, both members of that circle (admins are
    /// checked by the caller). Locking never creates guardianship.
    pub fn can_lock(&self, actor: UserId, subject: UserId, circle: CircleId) -> bool {
        self.guardians_of(subject).contains(&actor)
            && self.is_member(circle, actor)
            && self.is_member(circle, subject)
    }

    /// Whether `actor` may unlock `child` in `circle`: as for locking, and
    /// the unlock must not end another guardian's guardianship (they give it
    /// up themself, or an admin acts). Ending your own, even as the last
    /// guardian, is allowed: the child then becomes an unguarded minor.
    pub fn can_unlock(&self, actor: UserId, child: UserId, circle: CircleId) -> bool {
        self.can_lock(actor, child, circle)
            && self.is_locked(circle, child)
            && self.ends_only_own_guardianship(actor, child, circle)
    }

    /// Whether `actor` may remove `member` from `circle` (not their own exit,
    /// which is always allowed for adults). Needs `manage_members`; removing a
    /// locked child needs `guardian` and must not end another guardian's
    /// guardianship; removing a guardian of a child locked here is admin-only.
    pub fn can_remove_member(&self, actor: UserId, member: UserId, circle: CircleId) -> bool {
        if actor == member || !self.in_circle(actor, circle).has(Permission::ManageMembers) {
            return false;
        }
        if self.is_locked(circle, member)
            && !(self.guardians_of(member).contains(&actor)
                && self.ends_only_own_guardianship(actor, member, circle))
        {
            return false;
        }
        let removes_a_guardian = self.members_of(circle).any(|child| {
            self.is_locked(circle, child) && self.is_guardian_in(member, child, circle)
        });
        !removes_a_guardian
    }

    /// Whether `actor` may create a new tightening over `subject` through
    /// `circle`: `tighten_rules` there, and the subject isn't leaving.
    pub fn can_tighten_new(&self, actor: UserId, subject: UserId, circle: CircleId) -> bool {
        self.memberships
            .get(&(circle, subject))
            .is_some_and(|m| m.status == MembershipStatus::Active)
            && self
                .through(actor, subject, Owner::Circle(circle))
                .has(Permission::TightenRules)
    }

    /// Whether `actor` may propose a normal grant of `perms` from `circle`
    /// to `grantee` over `subject`. Needs `manage_grants`; never `guardian`
    /// (only the guardianship flows create it). Subjects without guardians
    /// consent themselves; for managed subjects (including every managed
    /// member under a circle-wide grant) `actor` can never give more than
    /// they hold over them in that circle.
    pub fn can_grant(
        &self,
        actor: UserId,
        grantee: UserId,
        subject: Subject,
        circle: CircleId,
        perms: PermissionSet,
    ) -> bool {
        if perms.contains(Permission::Guardian)
            || !self.in_circle(actor, circle).has(Permission::ManageGrants)
            || !self.is_member(circle, grantee)
        {
            return false;
        }
        let bounded = |u: UserId| -> bool {
            !self.is_managed(u)
                || user_level(perms)
                    .is_subset_of(self.through(actor, u, Owner::Circle(circle)).permissions)
        };
        match subject {
            Subject::User(u) => u != grantee && self.is_member(circle, u) && bounded(u),
            Subject::Device(d) => match self.device_owner.get(&d) {
                Some(&u) => u != grantee && self.is_member(circle, u) && bounded(u),
                None => false,
            },
            Subject::Circle(c) => {
                c == circle
                    && self
                        .members_of(circle)
                        .filter(|&u| u != grantee)
                        .all(bounded)
            }
        }
    }

    /// Whether `actor` may propose a guardianship grant over `child` to
    /// `grantee` in `circle` (adding a co-guardian; the grantee accepts).
    pub fn can_propose_guardian(
        &self,
        actor: UserId,
        grantee: UserId,
        child: UserId,
        circle: CircleId,
    ) -> bool {
        self.is_guardian_in(actor, child, circle)
            && grantee != child
            && self.is_member(circle, grantee)
            && !self.account(grantee).minor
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
