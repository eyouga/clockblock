# 0042 — Combined budgets: counters with spans, exchanged on every sync

- Status: Proposed
- Date: 2026-12-26
- Related: [budgets.md](../budgets.md), [0008](0008-configurable-offline-allowance.md), [0009](0009-overuse-report-or-debt.md), [0021](0021-precomputed-rollups.md), [0039](0039-personal-sync.md), [protocol.md §5](../protocol.md#personal-sync-over-http)

## Context
Devices share their rules (0039), but each counts its own time: a 1 h budget
is 1 h on the Mac and 1 h on the phone. M4 slice 4 makes it one budget.
Devices sync over HTTP every 30 s, may be offline for days, and must enforce
without the server. Time spent on two devices at once counts once
(`simultaneous: count_once`, the default in budgets.md §1).

## Decision
- **A device's counter for a budget window** is the time it counted
  (`used_ms`, only grows) and the **spans** when it counted, as start and end
  times. Merging two states of one device's counter takes the larger time and
  the union of the spans, so order, repeats and losses don't matter.
- **The combined time** of a window is the sum of the devices' times, less
  what their spans overlap *between* devices. Time without spans, or a
  device's spans overlapping themselves, never lowers it: a clock set back
  can't erase time. `model::usage` has this logic; it is always between the
  largest device's time and the sum.
- **Each sync carries the state, not deltas**: for every budget window
  open now, and closed ones the server has not heard the end of (8 days at
  most), the lineage, the window's local day, `used_ms`, and the spans if
  they changed. The server answers each with the combined time and what it
  holds for this device. The device then counts
  `combined + its own time since that request`.
- **Windows are the device's**: the server keys them by the local day they
  start on, and needs no time zone.
- **Spans are placed on the server's clock**: the device takes the server's
  time from each answer and moves it on by the larger of its wall and
  monotonic clocks' progress (monotonic time stops while a Mac sleeps; the
  wall clock can be set back).
- **Offline** a device goes on from the last combined time it heard, kept on
  disk: `offline_allowance: full`. Leaving the server keeps it too, so
  leaving is no way to get time back.
- **No leases while devices poll.** A total is at most two sync intervals old
  (one to send, one to hear), so what devices can overshoot online is about a
  minute. Leases would bound it no better, and would hold time back from the
  device in use for one that is not. They come with the strict offline
  allowances (`fraction`, `fixed`, `lease_only`), which need them.
- **Notices** about a budget that other devices brought to its next step wait
  until it is used here: one phone in a pocket doesn't announce the Mac's
  warning.
- **Resets** (dev mode, 0036) start a new *generation* of the window on the
  server, if it allows dev mode: every device's count made before is dropped,
  also one that hears of it late. A server that doesn't allow it answers with
  the time it knows, which undoes the reset.
- **Compatibility**: the fields are additive. An older server ignores them
  and answers none, and the device counts its own time as before. An older
  device's time is not in the total.
- **What the server keeps**: per device, budget and window, the time and the
  spans, for 16 days. No app or site names.

## Alternatives considered
- Leases first, as budgets.md §3 describes: see above.
- Deltas with sequence numbers: each needs an acknowledgement and care on
  every retry; whole states are a few kilobytes and heal themselves.
- Sums only (`count_each`): music on the Mac while reading on the phone would
  count twice.
- Raw events to the server, totals computed there: all of a person's activity
  leaves the device for a number; may come with history, opted into.
- One counter per install rather than per enrollment: a phone restored from a
  backup would share it with the old one and lose time. Enrolling again
  sends the same spans, so that time still counts once.

## Consequences
- `clockblock-server` and the apps can be updated in any order; budgets are
  combined once both devices and the server are.
- Overuse (two devices offline at once) shows as time over the limit. It is
  not deducted from later windows yet: the debt ledger (0009), and the choice
  of offline allowance, come next.
- `count_each`, `rollover` and per-rule time zones are not built.
- Two devices in different time zones share a window if it starts on the same
  local day.
