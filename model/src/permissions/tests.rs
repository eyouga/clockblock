use super::*;
use Permission::*;
use proptest::prelude::*;

fn member(d: &mut Directory, c: CircleId, u: UserId, lock: Lock) {
    d.memberships.insert(
        (c, u),
        Membership {
            lock,
            status: MembershipStatus::Active,
        },
    );
}

/// Adds an active grant, accepted by every current member of the circle.
fn grant(
    d: &mut Directory,
    c: CircleId,
    grantee: UserId,
    subject: Subject,
    perms: &[Permission],
) -> GrantId {
    raw_grant(d, c, grantee, subject, perms, false, true)
}

fn guardianship(d: &mut Directory, c: CircleId, guardian: UserId, child: UserId) -> GrantId {
    raw_grant(
        d,
        c,
        guardian,
        Subject::User(child),
        &[Guardian],
        true,
        true,
    )
}

fn raw_grant(
    d: &mut Directory,
    c: CircleId,
    grantee: UserId,
    subject: Subject,
    perms: &[Permission],
    guardianship: bool,
    accept: bool,
) -> GrantId {
    let id = GrantId::random();
    d.grants.push(Grant {
        id,
        circle: c,
        grantee,
        subject,
        permissions: PermissionSet::of(perms),
        guardianship,
        status: GrantStatus::Active,
    });
    if accept {
        let members: Vec<UserId> = d
            .memberships
            .keys()
            .filter(|(mc, _)| *mc == c)
            .map(|&(_, u)| u)
            .collect();
        for u in members {
            d.acceptances.insert((id, u));
        }
    }
    id
}

fn reduce(d: &mut Directory, u: UserId, c: CircleId, perms: &[Permission]) {
    d.reductions.push(SelfGrantReduction {
        user: u,
        circle: c,
        permissions: PermissionSet::of(perms),
        accepted: true,
    });
}

fn list(p: PermissionSet) -> Vec<Permission> {
    p.iter().collect()
}

const EVERYTHING_USER: [Permission; 9] = [
    ViewUsage,
    ViewDetails,
    TightenRules,
    LoosenRules,
    ApproveRequests,
    ReceiveAlerts,
    ManageDevices,
    ForgiveDebt,
    DecideDataOnRemoval,
];
const CIRCLE_ADMIN: [Permission; 4] = [ManageRules, ManageSettings, ManageMembers, ManageGrants];

/// permissions.md §9 examples 1 + 2: two parents, child in an open friend circle.
struct Family {
    d: Directory,
    bob: UserId,
    carla: UserId,
    leo: UserId,
    maya: UserId,
    family: CircleId,
    study: CircleId,
}

fn family() -> Family {
    let (bob, carla, leo, maya) = (
        UserId::random(),
        UserId::random(),
        UserId::random(),
        UserId::random(),
    );
    let (family, study) = (CircleId::random(), CircleId::random());
    let mut d = Directory::default();
    // Managed is derived from the lock + guardianship grants below (ADR 0027).
    d.accounts.insert(leo, Account::MINOR);
    member(&mut d, family, leo, Lock::Locked);
    for p in [bob, carla] {
        member(&mut d, family, p, Lock::Open);
    }
    for p in [bob, carla] {
        grant(&mut d, family, p, Subject::User(leo), &EVERYTHING_USER);
        guardianship(&mut d, family, p, leo);
        grant(&mut d, family, p, Subject::Circle(family), &CIRCLE_ADMIN);
    }
    reduce(&mut d, leo, family, &[ManageDevices, DecideDataOnRemoval]);

    member(&mut d, study, leo, Lock::Open);
    member(&mut d, study, maya, Lock::Open);
    for g in [leo, maya] {
        grant(
            &mut d,
            study,
            g,
            Subject::Circle(study),
            &[ViewUsage, TightenRules, LoosenRules, ViewDetails],
        );
        grant(
            &mut d,
            study,
            g,
            Subject::Circle(study),
            &[ManageMembers, ManageGrants],
        );
    }
    Family {
        d,
        bob,
        carla,
        leo,
        maya,
        family,
        study,
    }
}

fn sorted(mut v: Vec<UserId>) -> Vec<UserId> {
    v.sort();
    v
}

// ---------------------------------------------------------------------------
// Basics
// ---------------------------------------------------------------------------

#[test]
fn both_parents_manage_the_child() {
    let f = family();
    for p in [f.bob, f.carla] {
        let e = f.d.through(p, f.leo, Owner::Circle(f.family));
        assert!(e.has(LoosenRules) && e.has(ViewDetails) && e.has(Guardian));
    }
    assert_eq!(f.d.guardians_of(f.leo), sorted(vec![f.bob, f.carla]));
}

#[test]
fn friends_are_capped_by_incoming_cap() {
    let f = family();
    let e = f.d.through(f.maya, f.leo, Owner::Circle(f.study));
    assert!(e.has(TightenRules) && e.has(ViewUsage));
    assert!(
        !e.has(LoosenRules),
        "open circle must not loosen a child's rules"
    );
    assert!(!e.has(ViewDetails), "default cap excludes details");
    assert!(
        f.d.through(f.leo, f.maya, Owner::Circle(f.study))
            .has(LoosenRules)
    );
}

#[test]
fn checks_through_owner_do_not_leak_between_circles() {
    let f = family();
    assert!(
        !f.d.through(f.bob, f.leo, Owner::Circle(f.study))
            .has(TightenRules)
    );
    assert!(f.d.merged(f.bob, f.leo).has(LoosenRules));
    assert!(
        f.d.through(f.bob, f.leo, Owner::Instance)
            .permissions
            .is_empty()
    );
}

#[test]
fn circle_level_permissions_do_not_leak_to_users() {
    let f = family();
    assert!(!f.d.merged(f.bob, f.leo).has(ManageGrants));
    assert!(f.d.in_circle(f.bob, f.family).has(ManageGrants));
    assert!(
        !f.d.in_circle(f.maya, f.family).has(ManageGrants),
        "not a member"
    );
}

#[test]
fn proposed_grants_do_nothing() {
    let (a, b) = (UserId::random(), UserId::random());
    let c = CircleId::random();
    let mut d = Directory::default();
    member(&mut d, c, a, Lock::Open);
    member(&mut d, c, b, Lock::Open);
    let id = grant(&mut d, c, a, Subject::User(b), &[LoosenRules]);
    d.grants.iter_mut().find(|g| g.id == id).unwrap().status = GrantStatus::Proposed;
    assert!(d.merged(a, b).permissions.is_empty());
}

#[test]
fn device_grants_apply_to_that_device_only() {
    let mut f = family();
    let (tablet, phone) = (DeviceId::random(), DeviceId::random());
    f.d.device_owner.insert(tablet, f.leo);
    f.d.device_owner.insert(phone, f.leo);
    assert!(f.d.merged_device(f.bob, tablet).has(ManageDevices));
    grant(
        &mut f.d,
        f.study,
        f.maya,
        Subject::Device(tablet),
        &[ManageDevices, TightenRules],
    );
    let e = f.d.merged_device(f.maya, tablet);
    assert!(e.has(TightenRules) && !e.has(ManageDevices), "capped");
    assert_eq!(
        f.d.through_device(f.maya, phone, Owner::Circle(f.study))
            .permissions,
        f.d.through(f.maya, f.leo, Owner::Circle(f.study))
            .permissions,
        "the device grant does not reach the phone"
    );
}

// ---------------------------------------------------------------------------
// Consent
// ---------------------------------------------------------------------------

#[test]
fn circle_wide_grant_needs_each_adults_acceptance() {
    let (a, b, c_) = (UserId::random(), UserId::random(), UserId::random());
    let c = CircleId::random();
    let mut d = Directory::default();
    for u in [a, b, c_] {
        member(&mut d, c, u, Lock::Open);
    }
    let g = raw_grant(
        &mut d,
        c,
        a,
        Subject::Circle(c),
        &[TightenRules],
        false,
        false,
    );
    d.acceptances.insert((g, b));
    assert!(d.merged(a, b).has(TightenRules));
    assert!(d.merged(a, c_).permissions.is_empty(), "c hasn't accepted");
}

// ---------------------------------------------------------------------------
// Self-grant
// ---------------------------------------------------------------------------

#[test]
fn personal_scope_is_always_yours() {
    let f = family();
    for u in [f.leo, f.maya, f.bob] {
        let own = f.d.through(u, u, Owner::Personal(u));
        for p in [
            ViewUsage,
            ViewDetails,
            TightenRules,
            LoosenRules,
            ForgiveDebt,
        ] {
            assert!(own.has(p), "{p:?}");
        }
    }
}

#[test]
fn only_reducible_permissions_can_be_reduced() {
    let mut f = family();
    reduce(&mut f.d, f.maya, f.study, &[LoosenRules, ManageDevices]);
    let s = f.d.self_grant(f.maya);
    assert!(s.contains(LoosenRules));
    assert!(!s.contains(ManageDevices));
    assert!(
        !f.d.self_grant(f.leo).contains(ManageDevices),
        "family reduction"
    );
}

#[test]
fn leaving_a_circle_lifts_its_reduction() {
    let mut f = family();
    reduce(&mut f.d, f.maya, f.study, &[ManageDevices]);
    f.d.memberships.get_mut(&(f.study, f.maya)).unwrap().status = MembershipStatus::Leaving;
    assert!(
        !f.d.self_grant(f.maya).contains(ManageDevices),
        "cooldown running"
    );
    f.d.memberships.remove(&(f.study, f.maya));
    assert!(f.d.self_grant(f.maya).contains(ManageDevices));
    assert!(f.d.merged(f.leo, f.maya).permissions.is_empty());
}

#[test]
fn reductions_from_open_circles_dont_bind_managed_children() {
    let mut f = family();
    reduce(&mut f.d, f.leo, f.study, &[ReceiveAlerts]);
    assert!(f.d.self_grant(f.leo).contains(ReceiveAlerts));
}

#[test]
fn circle_grant_never_covers_the_grantee() {
    let (a, b) = (UserId::random(), UserId::random());
    let c = CircleId::random();
    let mut d = Directory::default();
    for u in [a, b] {
        member(&mut d, c, u, Lock::Open);
    }
    for u in [a, b] {
        grant(
            &mut d,
            c,
            u,
            Subject::Circle(c),
            &[TightenRules, LoosenRules],
        );
    }
    assert!(d.through(a, b, Owner::Circle(c)).has(LoosenRules));
    assert!(d.through(a, a, Owner::Circle(c)).permissions.is_empty());
}

// ---------------------------------------------------------------------------
// Guardianship (ADR 0026) and the final review's attack scenarios
// ---------------------------------------------------------------------------

#[test]
fn dormant_guardian_grant_does_not_activate_when_locked() {
    let mut f = family();
    grant(&mut f.d, f.study, f.maya, Subject::User(f.leo), &[Guardian]);
    member(&mut f.d, f.study, f.bob, Lock::Open);
    f.d.memberships.get_mut(&(f.study, f.leo)).unwrap().lock = Lock::Locked;
    assert!(f.d.is_locked(f.study, f.leo));
    assert!(!f.d.guardians_of(f.leo).contains(&f.maya));
}

#[test]
fn circle_wide_guardian_grant_never_counts() {
    let mut f = family();
    let tom = UserId::random();
    member(&mut f.d, f.family, tom, Lock::Open);
    raw_grant(
        &mut f.d,
        f.family,
        tom,
        Subject::Circle(f.family),
        &[Guardian],
        true,
        true,
    );
    assert!(!f.d.guardians_of(f.leo).contains(&tom));
}

#[test]
fn minors_cannot_be_guardians() {
    let mut f = family();
    let teen = UserId::random();
    f.d.accounts.insert(teen, Account::MINOR);
    member(&mut f.d, f.family, teen, Lock::Open);
    guardianship(&mut f.d, f.family, teen, f.leo);
    assert!(!f.d.guardians_of(f.leo).contains(&teen));
    assert!(!f.d.can_propose_guardian(f.bob, teen, f.leo, f.family));
}

#[test]
fn guardian_is_never_held_over_yourself_or_an_adult() {
    let mut f = family();
    assert!(!f.d.self_grant(f.bob).contains(Guardian));
    guardianship(&mut f.d, f.family, f.bob, f.carla);
    assert!(
        !f.d.merged(f.bob, f.carla).has(Guardian),
        "adults are never locked"
    );
}

#[test]
fn stale_lock_on_adult_is_ignored() {
    let mut f = family();
    f.d.memberships.get_mut(&(f.study, f.maya)).unwrap().lock = Lock::Locked;
    assert!(!f.d.is_locked(f.study, f.maya));
    assert!(!f.d.can_lock(f.leo, f.maya, f.study));
}

#[test]
fn only_guardians_lock() {
    let f = family();
    assert!(!f.d.can_lock(f.maya, f.leo, f.study), "not a guardian");
    assert!(
        !f.d.can_lock(f.bob, f.leo, f.study),
        "Bob isn't a member of the study circle"
    );
    assert!(f.d.can_lock(f.bob, f.leo, f.family));
    assert!(
        !f.d.can_lock(f.bob, f.carla, f.family),
        "adults are never locked"
    );
}

#[test]
fn removing_locked_children_and_guardians_is_restricted() {
    let mut f = family();
    let tom = UserId::random();
    member(&mut f.d, f.family, tom, Lock::Open);
    grant(
        &mut f.d,
        f.family,
        tom,
        Subject::Circle(f.family),
        &[ManageMembers],
    );
    assert!(
        !f.d.can_remove_member(tom, f.leo, f.family),
        "Tom isn't Léo's guardian"
    );
    assert!(
        !f.d.can_remove_member(f.bob, f.leo, f.family),
        "would end Carla's guardianship too (ADR 0027)"
    );
    assert!(
        !f.d.can_remove_member(f.bob, f.carla, f.family),
        "co-guardians: admin only"
    );
    assert!(!f.d.can_remove_member(tom, f.bob, f.family));
    assert!(
        f.d.can_remove_member(f.bob, tom, f.family),
        "an ordinary member"
    );
}

#[test]
fn co_guardian_is_proposed_by_an_existing_guardian() {
    let mut f = family();
    let uncle = UserId::random();
    member(&mut f.d, f.family, uncle, Lock::Open);
    assert!(f.d.can_propose_guardian(f.bob, uncle, f.leo, f.family));
    assert!(!f.d.can_propose_guardian(f.maya, uncle, f.leo, f.study));
    assert!(!f.d.can_propose_guardian(uncle, f.maya, f.leo, f.family));
}

#[test]
fn can_grant_rules() {
    let f = family();
    let tight = PermissionSet::of(&[TightenRules]);
    let loose = PermissionSet::of(&[LoosenRules]);
    assert!(f.d.can_grant(f.maya, f.maya, Subject::User(f.leo), f.study, tight));
    assert!(
        !f.d.can_grant(f.maya, f.maya, Subject::User(f.leo), f.study, loose),
        "bounded over a child"
    );
    assert!(
        !f.d.can_grant(f.maya, f.maya, Subject::Circle(f.study), f.study, loose),
        "circle-wide too"
    );
    assert!(
        f.d.can_grant(f.leo, f.leo, Subject::User(f.maya), f.study, loose),
        "adult consents"
    );
    assert!(
        !f.d.can_grant(f.leo, f.leo, Subject::User(f.leo), f.study, tight),
        "no self grants"
    );
    assert!(
        !f.d.can_grant(
            f.bob,
            f.carla,
            Subject::User(f.leo),
            f.family,
            PermissionSet::of(&[Guardian])
        ),
        "guardian only via guardianship flows"
    );
    assert!(
        !f.d.can_grant(f.leo, f.maya, Subject::User(f.leo), f.family, tight),
        "no manage_grants there"
    );
}

#[test]
fn leaving_members_get_no_new_tightenings() {
    let mut f = family();
    assert!(f.d.can_tighten_new(f.leo, f.maya, f.study));
    f.d.memberships.get_mut(&(f.study, f.maya)).unwrap().status = MembershipStatus::Leaving;
    assert!(!f.d.can_tighten_new(f.leo, f.maya, f.study));
    assert!(
        f.d.through(f.leo, f.maya, Owner::Circle(f.study))
            .has(TightenRules),
        "existing rules still apply"
    );
}

#[test]
fn minor_without_guardian_is_capped_everywhere() {
    let (kid, adult) = (UserId::random(), UserId::random());
    let c = CircleId::random();
    let mut d = Directory::default();
    d.accounts.insert(kid, Account::MINOR);
    member(&mut d, c, kid, Lock::Open);
    member(&mut d, c, adult, Lock::Open);
    grant(
        &mut d,
        c,
        adult,
        Subject::User(kid),
        &[ViewDetails, LoosenRules, TightenRules],
    );
    assert_eq!(
        d.merged(adult, kid).permissions,
        PermissionSet::of(&[TightenRules])
    );
    assert!(d.guardians_of(kid).is_empty());
    assert!(!d.can_lock(adult, kid, c));
    assert!(d.self_grant(kid).contains(LoosenRules));
}

// ---------------------------------------------------------------------------
// Derived `managed` and ending guardianship (ADR 0027, walkthrough Q3)
// ---------------------------------------------------------------------------

/// The guardian gives up their own guardianship grant(s) over `child`.
fn give_up_guardianship(d: &mut Directory, guardian: UserId, child: UserId) {
    for g in d
        .grants
        .iter_mut()
        .filter(|g| g.guardianship && g.grantee == guardian && g.subject == Subject::User(child))
    {
        g.status = GrantStatus::Revoked;
    }
}

#[test]
fn managed_is_derived_from_guardianship() {
    let mut f = family();
    assert!(f.d.is_managed(f.leo));
    assert!(!f.d.is_managed(f.maya) && !f.d.is_managed(f.bob));
    give_up_guardianship(&mut f.d, f.bob, f.leo);
    assert!(f.d.is_managed(f.leo), "Carla is still a guardian");
    give_up_guardianship(&mut f.d, f.carla, f.leo);
    assert!(!f.d.is_managed(f.leo));
    assert!(f.d.account(f.leo).minor, "an unguarded minor, not an adult");
}

#[test]
fn losing_the_last_guardian_leaves_no_orphan() {
    let mut f = family();
    // A grant over Léo in the open circle that he never accepted himself:
    // fine while guardians decide for him.
    let unaccepted = raw_grant(
        &mut f.d,
        f.study,
        f.maya,
        Subject::User(f.leo),
        &[TightenRules],
        false,
        false,
    );
    let counts = |d: &Directory| {
        d.through(f.maya, f.leo, Owner::Circle(f.study))
            .sources
            .get(&TightenRules)
            .is_some_and(|s| {
                s.contains(&Source::Grant {
                    circle: f.study,
                    grant: unaccepted,
                })
            })
    };
    assert!(counts(&f.d));

    f.d.memberships.get_mut(&(f.family, f.leo)).unwrap().lock = Lock::Open;

    assert!(!f.d.is_managed(f.leo));
    assert!(f.d.guardians_of(f.leo).is_empty());
    assert!(!counts(&f.d), "an unguarded minor consents himself");
    let family_now = f.d.through(f.bob, f.leo, Owner::Circle(f.family));
    assert!(family_now.has(TightenRules) && !family_now.has(LoosenRules));
    assert_eq!(f.d.cap(f.leo, f.family), default_incoming_cap());
}

#[test]
fn locks_lose_effect_with_the_last_guardian() {
    let mut f = family();
    give_up_guardianship(&mut f.d, f.bob, f.leo);
    give_up_guardianship(&mut f.d, f.carla, f.leo);
    assert!(
        !f.d.is_locked(f.family, f.leo),
        "the stored lock stays but has no effect"
    );
    assert!(!f.d.can_lock(f.bob, f.leo, f.family));
    assert_eq!(f.d.cap(f.leo, f.family), default_incoming_cap());
}

#[test]
fn nobody_ends_a_co_guardians_guardianship() {
    let mut f = family();
    assert!(
        !f.d.can_unlock(f.bob, f.leo, f.family),
        "would end Carla's guardianship"
    );
    assert!(!f.d.can_remove_member(f.bob, f.leo, f.family));

    give_up_guardianship(&mut f.d, f.carla, f.leo); // her own choice
    assert!(
        f.d.can_unlock(f.bob, f.leo, f.family),
        "ending your own, even as the last guardian, is allowed"
    );
    assert!(f.d.can_remove_member(f.bob, f.leo, f.family));
}

#[test]
fn co_guardian_anchored_elsewhere_keeps_guardianship() {
    let mut f = family();
    let grandparents = CircleId::random();
    member(&mut f.d, grandparents, f.carla, Lock::Open);
    member(&mut f.d, grandparents, f.leo, Lock::Locked);
    guardianship(&mut f.d, grandparents, f.carla, f.leo);

    assert!(
        f.d.can_unlock(f.bob, f.leo, f.family),
        "only Bob's own guardianship ends"
    );
    f.d.memberships.get_mut(&(f.family, f.leo)).unwrap().lock = Lock::Open;
    assert_eq!(f.d.guardians_of(f.leo), vec![f.carla]);
    assert!(f.d.is_managed(f.leo));
}

#[test]
fn unlocking_a_circle_without_guardianship_grants_ends_nothing() {
    let mut f = family();
    let school = CircleId::random();
    member(&mut f.d, school, f.bob, Lock::Open);
    member(&mut f.d, school, f.leo, Lock::Locked);
    assert!(f.d.is_locked(school, f.leo));
    assert!(f.d.can_unlock(f.bob, f.leo, school));
    assert!(
        !f.d.can_unlock(f.carla, f.leo, school),
        "Carla isn't a member there"
    );
    f.d.memberships.get_mut(&(school, f.leo)).unwrap().lock = Lock::Open;
    assert!(f.d.is_managed(f.leo), "Family still anchors both guardians");
    assert!(
        !f.d.can_unlock(f.bob, f.leo, school),
        "nothing left to unlock"
    );
}

#[test]
fn unknown_permission_names_are_ignored() {
    use serde::Deserialize;
    use serde::de::IntoDeserializer;
    use serde::de::value::{Error, SeqDeserializer};
    let names = vec!["view_usage".to_string(), "teleport".to_string()];
    let de: SeqDeserializer<_, Error> =
        SeqDeserializer::new(names.into_iter().map(|s| s.into_deserializer()));
    assert_eq!(
        PermissionSet::deserialize(de).unwrap(),
        PermissionSet::of(&[ViewUsage])
    );
}

// ---------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------

fn arb_perms() -> impl Strategy<Value = PermissionSet> {
    any::<u16>().prop_map(|b| PermissionSet(b & PermissionSet::all().0))
}

proptest! {
    #[test]
    fn order_independent(perms in prop::collection::vec(arb_perms(), 1..8), seed in any::<u64>()) {
        let f = family();
        let mut d = f.d.clone();
        for p in &perms {
            grant(&mut d, f.study, f.maya, Subject::User(f.leo), &list(*p));
        }
        let before = d.merged(f.maya, f.leo);
        let n = d.grants.len();
        let mut s = seed;
        for i in (1..n).rev() {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            d.grants.swap(i, (s >> 33) as usize % (i + 1));
        }
        prop_assert_eq!(before, d.merged(f.maya, f.leo));
    }

    /// Whatever an open circle grants (even flagged as guardianship), others
    /// never exceed the child's cap and never become guardians.
    #[test]
    fn open_circles_never_exceed_cap(perms in arb_perms(), cap in arb_perms(), g in any::<bool>()) {
        let f = family();
        let mut d = f.d.clone();
        d.incoming_caps.insert(f.leo, cap);
        raw_grant(&mut d, f.study, f.maya, Subject::User(f.leo), &list(perms), g, true);
        let e = d.merged(f.maya, f.leo);
        prop_assert!(e.permissions.is_subset_of(cap));
        prop_assert!(!e.has(Guardian));
    }

    #[test]
    fn invited_users_are_not_bound(perms in arb_perms()) {
        let (a, b) = (UserId::random(), UserId::random());
        let c = CircleId::random();
        let mut d = Directory::default();
        member(&mut d, c, a, Lock::Open);
        d.memberships.insert((c, b), Membership { lock: Lock::Open, status: MembershipStatus::Invited });
        let id = grant(&mut d, c, a, Subject::User(b), &list(perms));
        d.acceptances.insert((id, b));
        prop_assert!(d.merged(a, b).permissions.is_empty());
    }

    /// Permissions over yourself come only from the self-grant, and the
    /// personal-rule permissions are never reduced.
    #[test]
    fn self_permissions_only_from_self_grant(perms in arb_perms(), red in arb_perms()) {
        let f = family();
        let mut d = f.d.clone();
        grant(&mut d, f.study, f.maya, Subject::User(f.maya), &list(perms));
        d.reductions.push(SelfGrantReduction { user: f.maya, circle: f.study, permissions: red, accepted: true });
        let own = d.merged(f.maya, f.maya).permissions;
        prop_assert_eq!(own, d.self_grant(f.maya));
        prop_assert!(own.contains(LoosenRules) && own.contains(TightenRules) && own.contains(ViewUsage));
    }
}
