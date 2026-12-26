# 0019 — Visibility is admin/user-configurable; audit everything

- Status: Accepted
- Date: 2026-11-06
- Amended by: [0043](0043-history.md) (titles and addresses are on by default, on the device)
- Related: [security-privacy.md](../security-privacy.md)

## Decision
- Raw events are stored centrally; what is collected (titles, URLs) and who
  may view what is configured by admins, guardians and users — not imposed by
  the project.
- Privacy-preserving defaults (titles/URLs off, admin usage view off).
- Filtering at the source; every view of another person's data audited and
  visible to them.

## Consequences
- Fine-grained permission model and audit log are core features, not add-ons.
