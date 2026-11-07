# Permissions: circles, memberships and grants

[ADR 0022](adr/0022-circles-and-grants.md),
[ADR 0025](adr/0025-adult-consent-and-revocation.md).

There are no fixed roles like "guardian" or "partner" in the data model.
Parents, couples, friend groups and control groups are all built from the same
primitives. The UI hides them behind presets (§8).

The OIDC provider decides only one thing: who is an **instance admin**
([auth.md](auth.md)). Everything below lives in the app.

## 1. Primitives

| Primitive | What it is |
|---|---|
| **User** | A person. Flags: `minor`, `managed` (§5) |
| **Circle** | A named group of users: a family, a couple, a friend group, a school class. Owns rules, grants and settings |
| **Membership** | (circle, user) with a lock state (`open` or `locked`) and a status (`invited`, `pending_approval`, `active`, `leaving`) |
| **Grant** | *Grantee* holds *permissions* over a *subject*, given inside a circle |
| **Personal scope** | Each user's own implicit scope (not a circle). Holds their personal rules, settings and their **self-grant** |

- Membership is **many-to-many**: a user can be in any number of circles.
- A grant's **subject** is a user, a device, or its own circle.
- A grant counts only while **both** grantee and subject are *effective*
  members of its circle (`active`, or `leaving` during the exit cooldown).
  Someone who leaves loses their power over the others too.
- A grant over a circle covers every member **except the grantee**.
  Permissions over yourself come only from the self-grant (§3).
- Joining a circle shows its existing grants and settings that would apply to
  you; accepting the invitation is consent to them (§6).

## 2. Permissions

User-level (subject: a user or device):

| Permission | Allows | Checked |
|---|---|---|
| `view_usage` | See durations per category/app/domain | merged |
| `view_details` | See window titles and URLs (if collected at all) | merged |
| `receive_alerts` | Bypass used, device stopped reporting, rule not enforceable | merged |
| `manage_devices` | Enroll devices on the subject's behalf, revoke them, issue re-enrollment codes | merged |
| `decide_data_on_removal` | Choose what happens to the subject's data when removed | merged |
| `tighten_rules` | Create rules over the subject, make them stricter | **through owner** |
| `loosen_rules` | Make rules laxer, create exceptions, remove rules | **through owner** |
| `approve_requests` | Approve or reject requests ([rules.md §6](rules.md#6-change-requests)) | **through owner** |
| `forgive_debt` | Cancel debt on rules | **through owner** |
| `guardian` | Guardianship of one child (§5); only counts in managing circles | managing circles only |

Circle-level (subject: the circle itself):

| Permission | Allows |
|---|---|
| `manage_rules` | Edit or retract any rule owned by the circle |
| `manage_settings` | Edit the circle's settings and change policies (within [rules.md §6.3](rules.md#63-policies) bounds and §4) |
| `manage_members` | Invite and remove members; lock/unlock only as in §5 |
| `manage_grants` | Propose and change grants in the circle. Over a self-managed user the grant waits for their consent. Over a managed user, never more than the actor holds over them in that circle |

- **merged**: the union over every circle (§7), for visibility and devices.
- **through owner**: only grants from the circle that owns the rule or
  setting count; for personal-scope rules, only the self-grant. This is what
  makes "the friend group can loosen what the friend group set, nothing else"
  hold.
- In a managing circle, `manage_grants` cannot remove or reduce a
  co-guardian's grants: only that guardian themself or an admin can.
- `guardian` is special: see §5.
- The permission set is versioned ([versioning.md](versioning.md)); new
  permissions default to *not granted*.

## 3. The self-grant

Self-management is the self-grant: grantee and subject are the same user.

- It starts **full** (every user-level permission over yourself).
- A circle can **reduce** it while you are an effective member. Each reduction
  is stored with its source membership:
  `effective self-grant = full − ⋃ reductions from circles you are effectively in − personal reductions`.
- **Leaving a circle lifts its reductions automatically.** Nothing to restore,
  so leaving can never trap an adult.
- A circle's reduction over you is part of what you consent to when joining
  (or a change you accept later, §6).
- Personal reductions (you reduce your own) are a `tighten`. Removing one is a
  `loosen` under your personal policy, which is bounded
  ([rules.md §6.3](rules.md#63-policies)).
- Managed users: reductions come from their managing circles and are set by
  guardians.

## 4. Settings ownership

| Setting | Who can change it | Change request? |
|---|---|---|
| Circle settings, change policies, `on_author_leave`, `revoke_cooldown` | `manage_settings` in the circle | Yes, by the circle's own policy; raising `revoke_cooldown` also needs consent of every self-managed member (it binds them) |
| Personal settings and policies | The user (self-grant) | Yes, personal policy |
| Incoming cap, `join_approval` of a minor | Any guardian | Yes, managing circle policy |
| Instance settings | Admins | No (deployment config + audit) |

## 5. Minors and managed accounts

[ADR 0026](adr/0026-guardian-permission-and-minor-accounts.md).

Two independent account flags:

| Flag | Meaning |
|---|---|
| `minor` | Protective defaults: the incoming cap applies in every circle where the user isn't locked; title/URL collection off by default |
| `managed` | The account has at least one guardian. Implies `minor` in v1 |

### The `guardian` permission

Guardianship is an explicit user-level permission, **`guardian`**, granted
over one specific child.

- **Guardians of a child** = holders of an effective `guardian` grant over
  them. It only counts in a circle where the child is **locked** (a
  **managing circle**) and is never part of any incoming cap, so an open
  circle can never produce a guardian.
- It allows: locking and unlocking the child's memberships in circles the
  guardian belongs to; editing the child's incoming cap and `join_approval`;
  issuing device enrollment codes for the child; releasing the child.
- **Adding a co-guardian**: an existing guardian grants `guardian` over the
  child to another adult in a managing circle; that adult must accept.
- Co-guardians can't remove each other's `guardian` grant; only an admin, or
  the guardian giving it up themself.
- The first `guardian` grant and the first lock are always created together
  (paths below), so there is no chicken-and-egg.

### How accounts become minor or managed

Each path is enabled per instance by the admin.

1. **Child profile created by a guardian** (default on). An adult creates a
   profile for their child in the app. The account is `managed` from the
   start, with the creator as guardian in a new or existing family circle.
   The child needs **no OIDC account**: devices are enrolled with codes from
   the guardian. An OIDC identity can be linked later (guardian issues a link
   code; the child logs in once and enters it).
2. **OIDC claim marks minors** (default off). A configurable claim (a group
   such as `minors`, or the standard `birthdate` claim with
   `minor_below_age`) sets `minor` on login. The app offers to link a
   guardian: one side issues an invite code, both confirm, optionally admin
   approval. Linking makes the account `managed`.
3. **Admin conversion**. The admin flags an existing account and picks the
   guardian(s) and managing circle.

A **minor without a guardian** stays self-managed with the `minor` flag: they
can use personal rules and join open circles under the protective cap. Admin
setting `minor_requires_guardian_below_age` (default unset): under that age
the account is limited to its personal scope until a guardian is linked
(GDPR article 8 lets each country set a digital-consent age between 13 and
16; the admin decides what applies to their deployment).

### Release

Coming of age or on request: an admin, or every guardian agreeing (at least
one per managing circle). Effects: `managed` and `minor` cleared; all locks
removed; managing-circle reductions of the self-grant removed; every grant
over the user from former managing circles goes back to `proposed` and needs
the now-adult's consent; incoming cap deleted.

### Locked vs open memberships

| | Locked | Open |
|---|---|---|
| Set by | A guardian of that child who is a member of the circle, or an admin | The member |
| Who can be locked | Managed users only | — |
| Can the member leave? | No | Yes: managed users immediately; adults after the exit cooldown (§6) |
| Grants over the member | Uncapped | Capped by the **incoming cap** |

- A guardian can lock a child into the family circle and into a school
  circle. Locking needs the `guardian` permission, so nobody becomes a
  guardian by locking.
- Several guardians are normal (two parents). Their rules stack
  (most-restrictive wins). Concurrent edits use optimistic concurrency.

### Incoming cap

One cap per minor, editable by any guardian (instance default if there is
none): the maximum anyone can get over the child **outside managing
circles**. `guardian` is never in it. Default: `view_usage`,
`tighten_rules`, `receive_alerts`. Applies to user-level and device grants.

Open circles can therefore only make things stricter or more social, never
laxer or more invasive.

### Join approval

`join_approval` per managed user (minors without a guardian join freely,
under the cap):
- `when_granting` (default): guardian approval is needed to join a circle
  whose grants would apply to the child, **and** for any new or increased
  grant over the child in an open circle later.
- `always`: every join needs approval.

Leaving an open circle never needs approval.

### Outgoing permissions

Not capped. What a child can do to others comes from those others' consent.
Deferred idea ([open-questions.md](open-questions.md#deferred-ideas)).

## 6. Consent and leaving (adults)

[ADR 0025](adr/0025-adult-consent-and-revocation.md). Fixed, not
configurable away:

1. **Consent.** A grant over a self-managed user, or an increase of one, is
   `proposed` until that user accepts. Same for a new circle reduction of
   their self-grant.
2. **Transparency.** Every user can see every grant and reduction over them,
   from which circle, and the audit trail of their use.
3. **Exit.** A self-managed user can always revoke a grant over themselves or
   leave a circle. It takes effect after the circle's `revoke_cooldown`
   (default 48 h), **snapshotted when the exit starts**, capped by the
   instance `revoke_cooldown_max` (default 7 days). Nobody can approve, veto
   or block it.
4. **During the cooldown** the circle's rules still apply, but no new
   tightening from that circle can be created over the leaving member.
5. **Visibility.** Other members are notified when someone starts leaving or
   revoking.

Reducing a grant **you hold** over someone else is immediate.

## 7. Effective permissions

```
active(g)     = g.status ∈ {active, revoking}
member(c, u)  = membership status ∈ {active, leaving}

covers(g, S)  = g.subject = User(S)
              ∨ g.subject = Device(d) with owner(d) = S        -- device grants: for that device only
              ∨ g.subject = Circle(g.circle) ∧ S ≠ g.grantee

through(A, S, c)   -- c is a circle
  = ⋃ { user_level(g.perms) ∩ cap(S, c)
        | active(g), g.grantee = A ≠ S, g.circle = c,
          member(c, A), member(c, S), covers(g, S) }

through(A, S, personal) = self_grant(S) if A = S, else ∅

merged(A, S) = through(A, S, personal) ∪ ⋃_c through(A, S, c)

cap(S, c) = ALL                       if S is not minor
          = ALL                       if S's membership in c is locked
          = incoming_cap(S) or instance default otherwise
          (`guardian` is removed from every result outside managing circles)
```

- Every permission keeps its **source** (circle + grant) so the UI can show
  "via Family" or "via Gym buddies".
- Instance admins are not implicitly granted anything over users' data
  ([security-privacy.md](security-privacy.md)).
- Pure and order-independent (property-tested in `model/`).

## 8. Presets

The UI offers presets; each creates the circle (except Personal, which only
sets the personal scope), memberships, grants, self-grant reductions and
change policies. "Advanced" exposes the raw editor.

| Preset | Grants | Self-grant reduction | Default policies |
|---|---|---|---|
| **Personal** | — | — | Tighten immediate, loosen `delayed(24h)` |
| **Family** | Each guardian: all user-level over each child; circle-level for guardians | Child loses `loosen_rules`, `approve_requests`, `forgive_debt`, `manage_devices`, `decide_data_on_removal` | Changes immediate |
| **Accountability partners** | Each member over the others: `view_usage`, `tighten_rules`, `approve_requests`, `receive_alerts` | — | Loosen `delayed(24h)` |
| **Mutual control** (couple, friends) | Each member over the others: `view_usage`, `tighten_rules`, `loosen_rules`, `approve_requests`, `receive_alerts` | Member loses `loosen_rules`, `approve_requests`, `forgive_debt` | Changes by others immediate; own loosening only via requests |
| **Control group** | Members manage everyone except themselves | Member keeps only `view_usage` | Same as Mutual control |

Later: votes (`approval` with k > 1).

## 9. Examples

1. **Two parents.** Bob and Carla each hold everything over Léo in *Family*,
   where Léo is locked. Bob sets "Games 1 h/day", Carla sets "No games after
   21:00": both apply.
2. **Child in a friend group.** Léo joins *Study buddies* (open). The circle
   grants members `loosen_rules` over each other, but Léo's incoming cap only
   allows `tighten_rules`, so friends can add limits to Léo but never relax
   any. Léo can leave whenever he wants.
3. **Couple.** Alice and Sam use *Mutual control*. Sam can relax Alice's
   limits set in that circle; Alice can only request it. If Alice wants out,
   she starts leaving; Sam is notified; 48 h later the circle's rules and
   self-grant reduction stop applying.
4. **Friend's rule.** Léo holds `tighten_rules` over his friend Maya in
   *Study buddies* and set her a rule. He can retract it (author retraction,
   [rules.md](rules.md#64-who-can-remove-a-rule)); the retraction follows
   *Study buddies*' loosen policy.
