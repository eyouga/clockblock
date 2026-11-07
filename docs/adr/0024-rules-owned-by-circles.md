# 0024 — Rules are owned by their circle, not their author

- Status: Accepted
- Date: 2026-11-07
- Related: [rules.md](../rules.md#3-ownership-subjects-and-scopes)

## Context
With peers setting rules on each other, it must be clear who can remove a
rule, and what happens when its author or subject leaves. Author-owned rules
would vanish or become orphaned when the author leaves; tighten-only authors
couldn't fix their own mistakes.

## Decision
- A rule has an `owner` (instance, circle, personal scope), a `subject`
  (user, device, all members) and a recorded `author`.
- Removal paths: author (always, even with tighten-only), circle (`manage_rules`
  or later a vote), subject (`loosen_rules` on self or leaving), anyone with
  `loosen_rules` over the subject through the owner. All go through the
  owner's change policy.
- Subject leaves → that circle's rules stop applying. Author leaves →
  `on_author_leave`: `keep` (default), `retract`, `confirm`.
- Settings for a rule resolve rule → owner scope → instance.

## Consequences
- No ambiguous settings when a user is in several circles.
- Exception permission checks use the overridden rule's owner.
