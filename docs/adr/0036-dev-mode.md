# 0036 — Dev mode: developer tools for alpha testing

- Status: Proposed
- Date: 2026-12-15
- Related: [ADR 0034](0034-test-blocks.md), [rules.md §6](../rules.md#6-change-requests), [protocol.md §6](../protocol.md#6-local-ipc-desktop)

## Context
While clockblock is in alpha, the owner tries rules, limits and blocking
many times a day. Every loosening waits 24 h, a budget that ran out stays
out until the next day, and test blocks last at most 10 minutes. That
protection is the product, but it makes trying the product slow.

## Decision
- **Dev mode** is a device switch, kept in the core's database (`meta`),
  never synced, and **not a rule or a change request**: it turns on and off
  at once, from Settings → Developer or `clockblockctl dev on|off`.
- While it is on:
  - every change **applies at once**, whatever its direction and the
    `policy` settings;
  - a **waiting change can be applied now** (`pending.apply`);
  - **usage can be reset**: budgets' time for their current day or week
    goes back to zero (all budgets, or one); screen time is kept;
  - **test blocks** may last up to 24 h (10 min otherwise);
  - the control centers show the **raw state** (`state.get`, `status`) to
    debug enforcement.
- It is **visible and logged**: `status.dev_mode`, a notice on Today, and
  `dev_mode_on`, `dev_mode_off`, `usage_reset` and `change_applied` with
  `dev_mode: true` in the audit log.
- Only **developer builds** offer it: debug builds, and release builds
  made with the core's **`dev-mode` cargo feature**
  (`scripts/install-macos.sh --dev`, Gradle `-Pclockblock.dev=true`).
  Plain release builds leave it out: `dev.get` says `available: false`,
  clients hide the Developer section, `dev.set` is refused, and a switch
  left on by an earlier dev build is ignored.
- API: `dev.get` → `{available, on}`; `dev.set {on}`; `pending.apply {id}` →
  `{applied}`; `usage.reset {rule?}` → `{reset: [rule ids]}`. CLI:
  `clockblockctl dev [on|off]`, `apply-now <id>`, `reset-usage [rule]`.

## Alternatives considered
- Turning it on through the loosen delay: protects the user from
  themself, but the owner keeps it on during alpha, so the wait would buy
  nothing. Release builds lose the switch instead.
- An immediate `policy.loosen` in settings: changing it is itself a
  loosening that waits, and it would not reset usage or lengthen tests.
- Debug builds only: the owner tests on the release builds they use
  daily, so a release build can opt in.
- The feature on by default (the first version of this ADR): every build
  from source, and any build handed out, would carry a way to undo every
  rule at once.

## Consequences
- In a developer build, anyone at the device can undo every rule at once:
  acceptable for alpha testers, who choose it when they install. Published
  builds are plain release builds.
- Someone who can rebuild clockblock can add the feature, or change the
  code; build time only keeps the escape out of builds people did not
  choose it for.
- `cargo test` runs in debug, so it tests dev mode itself;
  `cargo test --release -p clockblock-core dev_mode` checks that release
  builds refuse it.
- With the sync server, dev mode stays device-local and must not let a
  device bypass rules owned by someone else; circles' rules will ignore it.
