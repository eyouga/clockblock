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

fn grant(
    d: &mut Directory,
    c: CircleId,
    grantee: UserId,
    subject: Subject,
    perms: &[Permission],
) -> GrantId {
    let id = GrantId::new();
    d.grants.push(Grant {
        id,
        circle: c,
        grantee,
        subject,
        permissions: PermissionSet::of(perms),
        status: GrantStatus::Active,
    });
    id
}

fn reduce(d: &mut Directory, u: UserId, c: Option<CircleId>, perms: &[Permission]) {
    d.reductions.push(SelfGrantReduction {
        user: u,
        circle: c,
        permissions: PermissionSet::of(perms),
        accepted: true,
    });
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
    let (bob, carla, leo, maya) = (UserId::new(), UserId::new(), UserId::new(), UserId::new());
    let (family, study) = (CircleId::new(), CircleId::new());
    let mut d = Directory::default();
    d.accounts.insert(leo, Account::MANAGED);
    for p in [bob, carla] {
        member(&mut d, family, p, Lock::Open);
        grant(&mut d, family, p, Subject::User(leo), &EVERYTHING_USER);
        grant(&mut d, family, p, Subject::User(leo), &[Guardian]);
        grant(&mut d, family, p, Subject::Circle(family), &CIRCLE_ADMIN);
    }
    member(&mut d, family, leo, Lock::Locked);
    reduce(
        &mut d,
        leo,
        Some(family),
        &[
            LoosenRules,
            ApproveRequests,
            ForgiveDebt,
            ManageDevices,
            DecideDataOnRemoval,
        ],
    );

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

#[test]
fn both_parents_manage_the_child() {
    let f = family();
    for p in [f.bob, f.carla] {
        let e = f.d.through(p, f.leo, Owner::Circle(f.family));
        assert!(e.has(LoosenRules) && e.has(ViewDetails));
    }
    let mut expected = vec![f.bob, f.carla];
    expected.sort();
    assert_eq!(f.d.guardians_of(f.leo), expected);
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
    // Léo has full circle permissions over Maya (adult, consented).
    assert!(
        f.d.through(f.leo, f.maya, Owner::Circle(f.study))
            .has(LoosenRules)
    );
}

#[test]
fn checks_through_owner_do_not_leak_between_circles() {
    // Maya may loosen Léo's rules nowhere; Bob may loosen family rules but
    // holds nothing through the study circle.
    let f = family();
    assert!(
        !f.d.through(f.bob, f.leo, Owner::Circle(f.study))
            .has(TightenRules)
    );
    assert!(f.d.merged(f.bob, f.leo).has(LoosenRules));
    assert_eq!(f.d.merged(f.bob, f.leo).sources[&LoosenRules].len(), 1);
}

#[test]
fn child_self_grant_cannot_loosen_but_can_tighten() {
    let f = family();
    let own = f.d.through(f.leo, f.leo, Owner::Personal(f.leo));
    assert!(!own.has(LoosenRules));
    assert!(own.has(TightenRules));
}

#[test]
fn leaving_a_circle_lifts_its_self_grant_reduction() {
    // Review finding 5: a reduced self-grant must not trap an adult.
    let (alice, sam) = (UserId::new(), UserId::new());
    let c = CircleId::new();
    let mut d = Directory::default();
    for u in [alice, sam] {
        member(&mut d, c, u, Lock::Open);
        grant(
            &mut d,
            c,
            u,
            Subject::Circle(c),
            &[TightenRules, LoosenRules],
        );
        reduce(
            &mut d,
            u,
            Some(c),
            &[LoosenRules, ApproveRequests, ForgiveDebt],
        );
    }
    assert!(!d.self_grant(alice).contains(LoosenRules));
    d.memberships.get_mut(&(c, alice)).unwrap().status = MembershipStatus::Leaving;
    assert!(
        !d.self_grant(alice).contains(LoosenRules),
        "cooldown still running"
    );
    d.memberships.remove(&(c, alice));
    assert!(d.self_grant(alice).contains(LoosenRules));
    assert!(d.merged(sam, alice).permissions.is_empty());
}

#[test]
fn circle_grant_never_covers_the_grantee() {
    let (a, b) = (UserId::new(), UserId::new());
    let c = CircleId::new();
    let mut d = Directory::default();
    for u in [a, b] {
        member(&mut d, c, u, Lock::Open);
        grant(
            &mut d,
            c,
            u,
            Subject::Circle(c),
            &[TightenRules, LoosenRules],
        );
        // Control group: members keep only view_usage over themselves.
        reduce(&mut d, u, Some(c), &EVERYTHING_USER[1..]);
    }
    assert!(d.through(a, b, Owner::Circle(c)).has(LoosenRules));
    assert!(!d.merged(a, a).has(LoosenRules));
    assert_eq!(d.merged(a, a).permissions, PermissionSet::of(&[ViewUsage]));
}

#[test]
fn proposed_grants_do_nothing() {
    let (a, b) = (UserId::new(), UserId::new());
    let c = CircleId::new();
    let mut d = Directory::default();
    member(&mut d, c, a, Lock::Open);
    member(&mut d, c, b, Lock::Open);
    let id = grant(&mut d, c, a, Subject::User(b), &[LoosenRules]);
    d.grants.iter_mut().find(|g| g.id == id).unwrap().status = GrantStatus::Proposed;
    assert!(d.merged(a, b).permissions.is_empty());
}

#[test]
fn circle_member_cannot_become_guardian_by_locking() {
    // Review finding 3: Maya holds manage_members + manage_grants in the
    // open circle but is not Léo's guardian.
    let f = family();
    assert!(!f.d.can_lock(f.maya, f.leo, f.study));
    assert!(
        !f.d.can_lock(f.bob, f.leo, f.study),
        "no manage_members there"
    );
    assert!(f.d.can_lock(f.bob, f.leo, f.family));
    assert!(
        !f.d.can_lock(f.bob, f.carla, f.family),
        "adults are never locked"
    );
}

#[test]
fn granting_over_child_is_bounded_by_what_you_hold() {
    let f = family();
    // Maya can only propose what she holds over Léo through the study circle.
    assert!(f.d.can_grant(f.maya, f.leo, f.study, PermissionSet::of(&[TightenRules])));
    assert!(!f.d.can_grant(f.maya, f.leo, f.study, PermissionSet::of(&[LoosenRules])));
    // Over an adult she may propose anything; consent decides.
    assert!(f.d.can_grant(
        f.leo,
        f.maya,
        f.study,
        PermissionSet::of(&[LoosenRules, ViewDetails])
    ));
    // Without manage_grants, nothing.
    assert!(!f.d.can_grant(f.leo, f.maya, f.family, PermissionSet::of(&[ViewUsage])));
}

#[test]
fn device_grants_apply_to_that_device_only() {
    let mut f = family();
    let (tablet, phone) = (DeviceId::new(), DeviceId::new());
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
    assert!(
        f.d.through_device(f.maya, tablet, Owner::Circle(f.study))
            .has(TightenRules)
    );
    assert_eq!(
        f.d.through_device(f.maya, phone, Owner::Circle(f.study))
            .permissions,
        f.d.through(f.maya, f.leo, Owner::Circle(f.study))
            .permissions,
        "the device grant does not reach the phone"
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
fn serde_uses_names() {
    #[derive(serde::Serialize)]
    struct W {
        p: PermissionSet,
    }
    let _ = W {
        p: PermissionSet::of(&[ViewUsage, ManageGrants]),
    };
    assert_eq!(
        PermissionSet::of(&[ViewUsage, ManageGrants])
            .iter()
            .collect::<Vec<_>>(),
        vec![ViewUsage, ManageGrants]
    );
}

// ---------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------

fn arb_perms() -> impl Strategy<Value = PermissionSet> {
    any::<u16>().prop_map(|b| PermissionSet(b & PermissionSet::all().0))
}

proptest! {
    /// Result is independent of grant order.
    #[test]
    fn order_independent(perms in prop::collection::vec(arb_perms(), 1..8), seed in any::<u64>()) {
        let f = family();
        let mut d = f.d.clone();
        for p in &perms {
            d.grants.push(Grant { id: GrantId::new(), circle: f.study, grantee: f.maya,
                subject: Subject::User(f.leo), permissions: *p, status: GrantStatus::Active });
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

    /// Whatever an open circle grants, others never exceed the child's cap.
    #[test]
    fn open_circles_never_exceed_cap(perms in arb_perms(), cap in arb_perms()) {
        let f = family();
        let mut d = f.d.clone();
        d.incoming_caps.insert(f.leo, cap);
        d.grants.push(Grant { id: GrantId::new(), circle: f.study, grantee: f.maya,
            subject: Subject::User(f.leo), permissions: perms, status: GrantStatus::Active });
        prop_assert!(d.merged(f.maya, f.leo).permissions.is_subset_of(cap));
    }

    /// No grant applies to someone who is only invited.
    #[test]
    fn invited_users_are_not_bound(perms in arb_perms()) {
        let (a, b) = (UserId::new(), UserId::new());
        let c = CircleId::new();
        let mut d = Directory::default();
        member(&mut d, c, a, Lock::Open);
        d.memberships.insert((c, b), Membership { lock: Lock::Open, status: MembershipStatus::Invited });
        d.grants.push(Grant { id: GrantId::new(), circle: c, grantee: a,
            subject: Subject::User(b), permissions: perms, status: GrantStatus::Active });
        prop_assert!(d.merged(a, b).permissions.is_empty());
    }

    /// Nobody but the user ever holds permissions over themselves, and
    /// those never exceed the self-grant.
    #[test]
    fn self_permissions_only_from_self_grant(perms in arb_perms(), red in arb_perms()) {
        let f = family();
        let mut d = f.d.clone();
        d.grants.push(Grant { id: GrantId::new(), circle: f.study, grantee: f.maya,
            subject: Subject::User(f.maya), permissions: perms, status: GrantStatus::Active });
        d.reductions.push(SelfGrantReduction { user: f.maya, circle: Some(f.study), permissions: red, accepted: true });
        prop_assert_eq!(d.merged(f.maya, f.maya).permissions, d.self_grant(f.maya));
    }
}

// ---------------------------------------------------------------------------
// Guardian permission and minor accounts (ADR 0026)
// ---------------------------------------------------------------------------

#[test]
fn guardian_only_counts_where_child_is_locked() {
    let mut f = family();
    // Maya gets a `guardian` grant in the open study circle: it does nothing.
    grant(&mut f.d, f.study, f.maya, Subject::User(f.leo), &[Guardian]);
    assert!(!f.d.guardians_of(f.leo).contains(&f.maya));
    assert!(!f.d.merged(f.maya, f.leo).has(Guardian));
    assert!(!f.d.can_lock(f.maya, f.leo, f.study));
}

#[test]
fn co_guardian_is_added_by_an_existing_guardian_only() {
    let f = family();
    let g = PermissionSet::of(&[Guardian]);
    assert!(f.d.can_grant(f.bob, f.leo, f.family, g));
    // Maya has manage_grants in the study circle but holds no guardian there.
    assert!(!f.d.can_grant(f.maya, f.leo, f.study, g));
}

#[test]
fn guardian_is_never_held_over_yourself_or_an_adult() {
    let mut f = family();
    assert!(!f.d.self_grant(f.bob).contains(Guardian));
    grant(
        &mut f.d,
        f.family,
        f.bob,
        Subject::User(f.carla),
        &[Guardian],
    );
    assert!(
        !f.d.merged(f.bob, f.carla).has(Guardian),
        "adults are never locked"
    );
}

#[test]
fn minor_without_guardian_is_capped_everywhere() {
    let (kid, adult) = (UserId::new(), UserId::new());
    let c = CircleId::new();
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
    // Nobody can lock a minor without guardians.
    assert!(!d.can_lock(adult, kid, c));
    // The minor keeps full personal control.
    assert!(d.self_grant(kid).contains(LoosenRules));
}
