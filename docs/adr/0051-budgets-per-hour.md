# 0051 — Budgets per hour

- Status: Accepted (2026-12-29, owner: "let's build all of this", about [android-blockers.md](../android-blockers.md))
- Date: 2026-12-29
- Changes: [0042](0042-combined-budgets.md) (how a window is named), [0047](0047-budgets-by-number-of-videos.md) (a window more)

## Context
"An hour a day" can be gone by nine in the morning. "Ten minutes an hour" keeps
an app available all day, in small amounts; Nudge and Curbox have both. A
window was named by the day it starts on, on the devices and on the server, so
an hour had no name.

## Decision
- **`window: hour`** for budgets of time and of videos. It starts on the
  clock's hour, whatever `day_start` says: everyone can see when it is over.
  A limit of time is under an hour, as an hour an hour limits nothing.
- **Both limits at once are two rules**, "10 min an hour" and "1 h a day". The
  strictest wins, as always.
- **A window of an hour is named by its local day and hour**: `window_day` and
  `window_hour` in the sync and on the server (migration 9). On a device it is
  one number, above those of days (`localtime::window_start`), so the counters
  keep their key and the database its shape.
- **Hours are kept for eight days on a device** and 16 on the server, like days,
  but then deleted: they would be 24 rows a day for every budget.

## Alternatives considered
- The last 60 minutes, moving along: fairer on paper, but "when may I go on?"
  has no simple answer, and combining devices would need every span of time.
- A window of any length: more to explain, and no one asked. The names have
  room for it.

## Consequences
- An older server refuses such a rule, and an older app keeps its other rules
  and says that it can't read this one. The server is updated first.
- The hour that comes twice in autumn is one window. In spring one is missing.
- Devices in different time zones share an hour only if their clocks show the
  same one, as with days.
