# 0027 — `managed` is derived; only you end your own guardianship

- Status: Accepted
- Date: 2026-12-14
- Amends: [0026](0026-guardian-permission-and-minor-accounts.md)
- Related: [permissions.md §5](../permissions.md#5-minors-and-managed-accounts),
  [walkthrough.md §10](../walkthrough.md#10-questions) (Q3)

## Context
ADR 0026 stored `managed` as an account flag meaning "has at least one
guardian", while guardianship itself only counts in circles where the child
is locked. The two could drift. Unlocking a child's last managing circle, or
removing the child from it, left a `managed` account with no guardian. Nobody
could lock the child again, because locking needs a guardian. Grants over the
child in open circles applied without the child's consent, because consent
is skipped for managed accounts. And `join_approval` had no approver.

The same actions let one guardian end a co-guardian's guardianship alone. Bob
unlocking Léo in *Family*, or removing him from it, silently removed Carla's
guardianship, although co-guardians can't remove each other.

## Decision
- `managed` is **derived, not stored**. An account is managed while at least
  one guardianship grant over it counts: effective, carrying `guardian`, held
  by an adult member, in a circle where the child (flagged `minor`) is
  locked. Only `minor` is stored, and every path that makes an account
  managed sets it.
- When the last guardianship ends, by any path (a guardian's exit, giving the
  grant up, unlocking, removal, admin action), the account is an **unguarded
  minor**. It is capped everywhere, consents to grants itself, and its locks
  have no effect. Admins are notified. This generalises "last guardian
  leaves" from ADR 0026.
- **Nobody ends someone else's guardianship.** Unlocking a child in a circle,
  or removing them from it, is refused when another guardian would lose
  their guardianship, that is, when all of that guardian's counting
  guardianship grants are in that circle. That guardian gives it up themself,
  or an admin acts. Ending your own guardianship is always allowed, including
  as the last guardian; the UI warns first.
- Release (ADR 0026) is unchanged: it is the path to *adult*. Losing the last
  guardian is the path to *minor*.

## Alternatives considered
- Keep the stored flag and guard every path that can remove the last
  guardian. Every future path needs its own guard, and one miss recreates the
  orphan.
- Refuse a sole guardian's unlock or removal of the child. That forces
  Release (which makes the child an adult) or leaving the circle, both worse
  for a young child.
- Treat unlocking the last managing circle as Release. That turns a child
  into an adult through a lock change.

## Consequences
- The orphan state can't be represented, and no job is needed to keep a flag
  in sync.
- `users.is_managed` leaves the schema. The server derives it (and may cache
  it) from `grants` and `circle_members`. `directory` emits a domain event
  when a child's last guardianship ends, for the admin alert.
- Ending a co-guardianship takes two steps: each guardian gives up their
  own, or an admin acts.
- Deriving `managed` scans the child's grants. Index guardianship grants by
  subject, together with the existing (circle, grantee) index item in
  [open-questions.md](../open-questions.md).
