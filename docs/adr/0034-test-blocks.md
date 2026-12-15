# 0034 — Test blocks: try enforcement without writing a rule

- Status: Proposed
- Date: 2026-12-14
- Related: [ADR 0012](0012-emergency-bypass.md), [ADR 0030](0030-macos-and-firefox-mechanisms.md), [ADR 0031](0031-android-mechanism.md), [client.md §2](../client.md#2-core-responsibilities)

## Context
To check that blocking works on a device (a new install, a new platform, an
OS update, a browser without its extension), the owner had to write a rule
that limits something now, then remove it. Removing it is a loosening, so it
waits 24 h. Testing should be one action, on every platform, and go through
the same path as real enforcement.

## Decision
- A **test block** is a level (block, a 10 s pause, or warn) on a few apps
  or sites for a few minutes: 2 min by default, at most 10 min (24 h in
  dev mode, [ADR 0036](0036-dev-mode.md)). The core
  holds at most one; starting another replaces it.
- The core **merges it into the desired state**: each test target gets an
  entry at the stricter of its rules' level and the test's level. Enforcers
  need no change: they apply entries as they always do, so a test exercises
  the real path (block screen, pause, warning, the browser block page).
- It is **not a rule and not a change request**. It can only add
  strictness, only for minutes, and ending it removes only what it added,
  so it cannot be used to loosen anything. It ends on its own (a
  `test_ended` notice) or on request.
- The **emergency bypass lifts it** like a rule, so the bypass can be tried
  on it too.
- Explanations carry it (`explain` → `test`, `status` → `test`), so block
  screens say it is a test and how to end it. `explain`'s `level` is what
  is enforced: the rules' level, or the test's when stricter.
- Starting and ending are **logged** in the audit log. The test itself is
  kept in memory: restarting the core ends it.
- Device-local: with the sync server it is neither synced nor counted. To
  test several devices, start a test on each.
- API: `test.start {targets, level?, duration?}` → `{targets, level,
  until_ms, left_secs}`; `test.end` → `{ended}`. CLI: `clockblockctl test
  example.com --app com.apple.calculator [--pause | --warn] [--for 2m]`,
  `clockblockctl test --end`. The control centers have *Test blocking…* on
  Today, suggesting harmless targets (a calculator, `example.com`).

## Alternatives considered
- A "preview the block screen" button: tests the screen, not detection,
  the desired state or the enforcer, which are what break.
- A temporary rule with an expiry: rules are bundles and change requests
  with history; a throwaway rule would clutter both and its removal would
  still be a loosening.
- Exempting rule removal from the delay "when it was just added": a
  loophole in the one protection that matters most.

## Consequences
- `DesiredState` entries may now come from the test as well as rules;
  enforcers cannot tell them apart, which is the point.
- Android tests apps only until websites are enforced there (ADR 0031).
