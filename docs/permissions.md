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
| **User** | A person. Flag `minor`; `managed` is derived from guardianship (§5) |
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
- **Consent is per subject.** A grant applies to a user without guardians
  only once *that user* has accepted it (stored per grant and user, so a
  circle-wide grant is accepted by each member separately). Joining a circle
  shows its existing grants and reductions; accepting the invitation records
  acceptance of each of them (§6).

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
| `guardian` | Guardianship of one child (§5). Only from a guardianship grant naming that child, in a circle where the child is locked | managing circles only |

Circle-level (subject: the circle itself):

| Permission | Allows |
|---|---|
| `manage_rules` | Edit or retract any rule owned by the circle |
| `manage_settings` | Edit the circle's settings and change policies (within [rules.md §6.3](rules.md#63-policies) bounds and §4) |
| `manage_members` | Invite and remove members. Removing a **locked** member needs `guardian` over them; removing a **guardian** from a managing circle needs an admin (§5) |
| `manage_grants` | Propose and change grants in the circle. Over a user without guardians the grant waits for their consent. Over a managed user, never more than the actor holds over them in that circle (for a circle-wide grant: over every managed member). Never `guardian` (only the guardianship flows) |

- **merged**: the union over every circle (§7), for visibility and devices.
- **through owner**: only grants from the circle that owns the rule or
  setting count. This is what makes "the friend group can loosen what the
  friend group set, nothing else" hold. Personal-scope rules belong to their
  user only (§3).
- In a managing circle, `manage_grants` cannot remove or reduce a
  co-guardian's grants: only that guardian themself or an admin can.
- `guardian` is special: see §5.
- The permission set is versioned ([versioning.md](versioning.md)); new
  permissions default to *not granted*.

## 3. The self-grant

The self-grant is what a user holds over themselves.

- **Your personal scope is always yours.** You always hold `view_usage`,
  `view_details`, `tighten_rules`, `loosen_rules` and `forgive_debt` over your
  personal rules. Loosening them (including forgiving your own debt) is a
  change under your personal `loosen` policy, which is bounded
  ([rules.md §6.3](rules.md#63-policies)). Nothing can reduce this, so nobody
  can be locked out of their own settings.
- **Circle rules are never yours to loosen.** Circle grants never cover the
  grantee, so you can only relax a circle's rules over you through requests
  or by leaving. That is what makes Mutual control and control groups work;
  it needs no reduction.
- **Reducible part.** A circle can reduce only `manage_devices`,
  `decide_data_on_removal` and `receive_alerts` over yourself, e.g. so a
  control-group member can't unenroll their own laptop. Each reduction is
  stored with its circle and counts only while you are effectively in it:
  `self-grant = full − ⋃ accepted reductions from circles you are effectively in`.
- **Leaving a circle lifts its reductions automatically.**
- Adults accept a circle's reductions (on joining or later, §6). For managed
  users, reductions from their managing circles are set by guardians and
  need no acceptance; reductions from open circles are ignored.

## 4. Settings ownership

| Setting | Who can change it | Change request? |
|---|---|---|
| Circle settings, change policies, `on_author_leave`, `revoke_cooldown` | `manage_settings` in the circle | Yes, by the circle's own policy; raising `revoke_cooldown` also needs consent of every self-managed member (it binds them) |
| Personal settings and policies | The user (self-grant) | Yes, personal policy |
| Incoming cap, `join_approval` of a minor | Any guardian | Yes, managing circle policy |
| Instance settings | Admins | No (deployment config + audit) |

## 5. Minors and managed accounts

[ADR 0026](adr/0026-guardian-permission-and-minor-accounts.md),
[ADR 0027](adr/0027-derived-managed-and-own-guardianship.md).

Two account properties:

| Property | Meaning |
|---|---|
| `minor` | Stored flag. Protective defaults: the incoming cap applies in every circle where the user isn't locked; title/URL collection off by default |
| `managed` | **Derived, never stored**: the account has at least one guardian (below). Implies `minor` in v1: every path that makes an account managed sets `minor` |

### The `guardian` permission

Guardianship is an explicit user-level permission, **`guardian`**, carried
only by **guardianship grants**.

- A guardianship grant names **one child** as subject (never a circle or a
  device) and is created only by the guardianship flows: a child profile,
  an approved link, admin conversion, or an existing guardian adding a
  co-guardian. `guardian` in any other grant is ignored, so a dormant or
  circle-wide grant can never turn into guardianship when a child is locked.
- **Guardians of a child** = grantees of an effective guardianship grant over
  them, in a circle where the child is **locked** (a **managing circle**).
  The grantee must be an adult and must have accepted the grant. The child is
  `managed` exactly while at least one such grant counts.
- It allows: locking and unlocking the child's memberships in circles the
  guardian belongs to; removing the child from a managing circle; editing the
  child's incoming cap and `join_approval`; issuing device enrollment codes
  for the child; releasing the child.
- **Adding a co-guardian**: an existing guardian proposes a guardianship
  grant over the child to another adult member of a managing circle; that
  adult accepts.
- Co-guardians can't remove each other's guardianship grant or remove each
  other from a managing circle; only an admin can, or the guardian giving it
  up themself.
- **Nobody ends someone else's guardianship.** Unlocking the child in a
  circle, or removing them from it, is refused if another guardian would lose
  their guardianship (all their counting guardianship grants over the child
  are in that circle). That guardian gives it up themself, or an admin acts.
  Ending your own is always possible: give up your grant, unlock, remove the
  child, or leave. The UI warns first.
- **Last guardian gone.** When the last guardianship ends, by any path (an
  exit, giving it up, unlocking, removal, an admin), the child is no longer
  managed: an unguarded `minor` (protective cap everywhere, consents to
  grants themself, locks have no effect, `minor_requires_guardian_below_age`
  applies). Admins are notified. Adults can always leave (§6), so this can't
  be prevented, only made deliberate.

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
   guardian: one side issues an invite code, both confirm, then **an admin
   approves** (setting `guardian_link_requires_admin`, default on). Only
   accounts flagged `minor` can be linked. Linking makes the account
   `managed`.
3. **Admin conversion**. The admin flags an existing account and picks the
   guardian(s) and managing circle.

A **minor without a guardian** stays self-managed with the `minor` flag: they
can use personal rules and join open circles under the protective cap. Admin
setting `minor_requires_guardian_below_age` (default unset): under that age
the account is limited to its personal scope until a guardian is linked
(GDPR article 8 lets each country set a digital-consent age between 13 and
16; the admin decides what applies to their deployment).

### Release

On request: an admin, or **all** current guardians agreeing. Never automatic;
if a birthdate is known the app reminds guardians and admins when it passes
`minor_below_age`. Effects: `minor` cleared; guardianship grants ended and
all locks removed (so the account is no longer managed); managing-circle
reductions of the self-grant removed; every grant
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
  circle. Locking needs `guardian`, and locking never creates guardianship,
  so nobody becomes a guardian by locking.
- A lock only has effect on a `managed` account; a stale lock on an adult or
  unguarded minor is ignored.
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

1. **Consent.** A grant over a user without guardians, or an increase of one,
   applies to them only after they accept it (per grant and user). Same for a
   circle reduction of their self-grant.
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

anchor(g, S)  = g is a guardianship grant with subject User(S), active(g),
                guardian ∈ g.perms, S flagged minor, g.grantee not flagged minor,
                member(g.circle, g.grantee), S's stored lock in g.circle = locked
managed(S)    = ∃ g: anchor(g, S)                    -- derived, never stored
locked(S, c)  = S's stored lock in c = locked ∧ managed(S)
guardians(S)  = { g.grantee | anchor(g, S) }

covers(g, S)  = g.subject = User(S)
              ∨ g.subject = Device(d) with owner(d) = S        -- device grants: for that device only
              ∨ g.subject = Circle(g.circle) ∧ S ≠ g.grantee
consented(g, S) = managed(S) ∨ accepted(g, S)

through(A, S, c)   -- c is a circle
  = ⋃ { strip(g, S, user_level(g.perms) ∩ cap(S, c))
        | active(g), g.grantee = A ≠ S, g.circle = c,
          member(c, A), member(c, S), covers(g, S), consented(g, S) }

strip(g, S, P) = P                 if anchor(g, S)
               = P − {guardian}    otherwise

through(A, S, personal) = self_grant(S) if A = S, else ∅

merged(A, S) = through(A, S, personal) ∪ ⋃_c through(A, S, c)

cap(S, c) = ALL                       if S is not minor
          = ALL                       if locked(S, c)
          = incoming_cap(S) or instance default otherwise
```

- **Leaving members:** while an exit is in its cooldown, existing grants keep
  applying but no new tightening from that circle may be created over the
  leaving member (`can_tighten_new` in the model).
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
| **Family** | Each guardian: a guardianship grant + all user-level over each child; circle-level for guardians | Child loses `manage_devices`, `decide_data_on_removal` | Changes immediate |
| **Accountability partners** | Each member over the others: `view_usage`, `tighten_rules`, `approve_requests`, `receive_alerts` | — | Loosen `delayed(24h)` |
| **Mutual control** (couple, friends) | Each member over the others: `view_usage`, `tighten_rules`, `loosen_rules`, `approve_requests`, `receive_alerts` | — | Changes by others immediate; your own loosening of circle rules only via requests |
| **Control group** | Members manage everyone except themselves | Member loses `manage_devices` | Same as Mutual control |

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
   grants stop applying.
4. **Friend's rule.** Léo holds `tighten_rules` over his friend Maya in
   *Study buddies* and set her a rule. He can retract it (author retraction,
   [rules.md](rules.md#64-who-can-remove-a-rule)); the retraction follows
   *Study buddies*' loosen policy.
