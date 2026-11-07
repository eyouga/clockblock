# 0018 — UI-first rules with export/import and git mode

- Status: Accepted
- Amended by: 0023 (loosen delay → change policies)
- Date: 2026-11-06
- Related: [rules.md](../rules.md#9-ui-export-import-git-mode)

## Context
Non-technical guardians must manage rules without files; technical users want
rules in version control.

## Decision
- Rules managed in the web UI by default, with templates and presets.
- Versioned export/import bundles (YAML/JSON).
- Optional git mode per scope (read-only in UI, applied from a directory).
- Deployment config stays in files/env (git).
- All paths go through the same permissions and loosen-delay logic.

## Consequences
- Bundle format is a public, versioned contract.
