# Budgets, accounting, offline, debt and bypass

Built so far ([ADR 0042](adr/0042-combined-budgets.md)): combined budgets
over a person's devices with `count_once`, and `offline_allowance: full`.
Not yet: leases, the other offline allowances, the debt ledger, `count_each`,
`rollover`, `timezone`.

## 1. What counts as usage

Options are set per rule, with defaults resolved rule → owner scope →
instance ([rules.md](rules.md#settings-resolution)):

| Option | Values | Default |
|---|---|---|
| `simultaneous` | `count_once` (wall-clock union across devices), `count_each` | `count_once` |
| `day_start` | local time; the daily reset point (weekly/monthly windows start at it too) | 04:00 |
| `timezone` | user tz / device tz | user tz (from profile) |
| `rollover` | `none`, `capped(d)` | `none` |

**Someone has to be there** ([ADR 0055](adr/0055-away-log.md)). Locked, with
the screen off, or without input for 3 minutes, nothing counts. Sound shows that
someone is there if it comes from a tab that can be seen or a floating video,
and its site counts beside the app in front. Time since the last sign of someone
is *not yet sure*: it counts for blocking at once, goes into the counter at the
next sign, and is dropped if none comes. The 3 minutes are fixed; the setting of
the timeline is for views only.

`count_once` needs to know when each device counted: devices send the spans
with their counters and the server computes the union; in between, a client
adds its own usage to the last total it heard.

A budget is combined unless its rule says `combined: false`: then each device
has the whole limit.

## 2. Counters

[ADR 0042](adr/0042-combined-budgets.md); logic in `model::usage`.

- Per (user, device, rule lineage or the id made from it for another unit,
  window): the time counted, which only
  grows, and the spans (start, end) when it was counted.
- Merge = per device the larger time and the union of the spans (a G-counter
  CRDT with intervals). Order of delivery and duplicates do not matter.
- Combined = sum over devices, less what spans overlap between devices. It is
  never below one device's time, nor above the sum.
- A window is named by the local day it starts on, one of an hour by its day
  and hour ([ADR 0051](adr/0051-budgets-per-hour.md)). Counters are kept for 16
  days.
- Spans are on the server's clock, so devices with wrong clocks still agree
  on what was at the same time.
- A budget other devices brought to its next step takes effect here at once,
  but its notice waits until it is used here.

### Earned time
[ADR 0046](adr/0046-earned-time-progress-api.md). An `earning` rule counts the
time on its targets, or the results an app reports, like a combined budget does, in the window of the budget
it names. Devices are added up first, then divided by `every`. The limit is
worked out from that whenever it is needed; nothing about it is stored. That
goes for time that is kept too ([ADR 0053](adr/0053-kept-time.md)): each window
takes what the one before left over, from two weeks back on.

### Videos
[ADR 0047](adr/0047-budgets-by-number-of-videos.md). A budget with
`limit: 10 videos` counts videos that a source tells apart, a millisecond for
each in the same counters. It counts at most one more than its limit. A rule
that counts something other than time has a counter id of its own, made from its
lineage and the unit, so a changed unit starts at zero. Budgets per visit stay
in the device's memory.

## 3. Leases

Not built: devices ask for the total every 30 s, which bounds overshoot to
about a minute. Needed for the strict offline allowances (§4).

Goal: tight combined budgets without a network round-trip per check.

- Device asks for a lease on a rule window: `request(rule, window, wanted)`.
- Server grants `min(wanted, remaining_for_user / active_devices, lease_max)`.
  An **active device** holds a lease or reported usage for that rule within
  the last lease TTL; all weigh equally in v1.
  Defaults: `lease_max = 10 min`, `lease_min = 1 min`.
- Device spends lease locally; renews at 50 % consumption or on expiry
  (default TTL 15 min).
- Unused lease returns to the pool on renewal/expiry.
- When remaining budget < `lease_min`, server grants the remainder to the
  device that asks first; others get 0 → block when local lease runs out.
- Maximum overshoot while online ≈ sum of outstanding leases.

## 4. Offline allowance

[ADR 0008](adr/0008-configurable-offline-allowance.md).

When the device cannot reach the server, it continues with:

| `offline_allowance` | Behaviour |
|---|---|
| `full` (default) | Device may spend the full remaining budget as of its last sync (its current lease is part of that, not added) |
| `fraction(p)` | Only p × remaining |
| `fixed(d)` | Fixed amount per window while offline |
| `lease_only` | Only the current lease (fail closed afterwards) |

Built: `full`. The last total heard is kept on disk, also after a restart or
after leaving the server, so neither gives time back.

Default is `full` on purpose: a strict default can lock someone out of
something important in an emergency. Abuse potential is accepted and handled
by overuse reporting/debt.

On reconnect: device uploads usage; server computes combined total;
overuse handled per §5.

### Clock integrity
- Accounting uses monotonic time between syncs.
- On reconnect the server compares device wall clock vs server time and the
  device's monotonic deltas; large discrepancies flagged on the device page
  (`clock_skew_detected`), events re-timed using monotonic deltas from last
  sync anchor.

## 5. Overuse: report or debt

[ADR 0009](adr/0009-overuse-report-or-debt.md). Not built: overuse shows as
time over the limit, and the next window starts fresh.

| `overuse` | Behaviour |
|---|---|
| `report` | Overuse shown in history/UI, holders of `receive_alerts` alerted if configured; next window starts fresh |
| `debt` (default) | Overuse reduces following window(s) budget, worked out from the counters like [kept time](adr/0053-kept-time.md) |

Debt options:
- `debt_max_per_window` (default 50 % of limit): never take more than this
  from one window; rest carried forward.
- `debt_expiry` (default 7 windows): unpaid debt expires.
- Forgiving debt needs `forgive_debt` over the user and is a `loosen` change
  request ([rules.md](rules.md#6-change-requests)); audited.

Sources of overuse: online lease overshoot (usually ignored below a threshold,
default 1 min), offline overuse, bypass time (if `bypass_counts_as_debt`).

## 6. Escalation timing

- Warnings at configured thresholds, using local estimate.
- Friction/grace as per escalation profile ([rules.md](rules.md#escalation-profile)).
- Block when local estimate ≥ limit (+grace) or lease exhausted with no
  renewal possible and allowance spent.

## 7. Emergency bypass

[ADR 0012](adr/0012-emergency-bypass.md).

- Always available from block page/overlay, app, CLI. Never blocked by the
  enforcer.
- Requires a typed reason (min length configurable, default 10 chars).
- Optional friction before activation (delay, phrase) — configurable.
- Duration: default 15 min, max configurable; can be ended early.
- Scope: one target, a category, or everything (configurable which are
  allowed).
- Limits: `bypass_rate_limit` (default none; e.g. 2/day), when exceeded the
  bypass still works but triggers an alert ("emergency" must never be
  impossible).
- Logged in `bypasses` + audit; visible to the user and to everyone with
  `receive_alerts` over them; push notification to them (default on for
  managed users).
- Never a change request: nobody approves, delays or vetoes a bypass.
- Personal defaults (`settings.bypass`): reason ≥ 10 characters, 15 min,
  max 1 h, no delay.
- `bypass_counts_as_debt` (default false). When on, bypass time is charged as
  debt to every budget rule the bypass suppressed during that time, each by
  the time it actually suppressed.
- Works offline: recorded locally and uploaded on reconnect.

## 8. Requests for more time

- Any user can send "request +N min" / "request exception" from the block
  page. It is a `loosen` change request on the rule's owner
  ([rules.md](rules.md#6-change-requests)).
- Holders of `approve_requests` get a push. Default policy for managed users:
  `approval(1)`. A self-managed user's own request follows their personal
  `loosen` policy (e.g. 24 h delay, which makes it mostly useless, on purpose).
- It is a **request** ([rules.md §6.1](rules.md#61-changes-and-requests)):
  approved by a holder of `approve_requests` through the rule's owner. The
  approval creates a time-limited exception on behalf of the owner, so it
  works even if the approver has no `loosen_rules` (audited).
- Offline: request queued; not granted until approved.

## 9. Testing

- All of this is pure logic in core/server with an injected clock.
- Property tests: counter merge commutative/associative/idempotent; precedence
  order-independent; debt never makes budget negative beyond configured max.
- Scenario tests: the scenarios in [design.md](design.md#8-example-scenarios-acceptance-level)
  as end-to-end tests with fake devices.
