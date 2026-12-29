# 0050 — Counter, reminders, widget, and turning back

- Status: Accepted (2026-12-29, owner: "let's build all of this", about [android-blockers.md](../android-blockers.md))
- Date: 2026-12-29
- Built: Android; turning back also on the Mac and in the browser
- Related: [0048](0048-harder-pauses.md), [0049](0049-hiding-parts-that-share-a-screen.md), [client.md](../client.md)

## Context
Limits only speak up at their end. Nudge and Curbox also help before that: they
show what is left, remind after a long time, and offer something better to do.
None of that limits anything.

## Decision
- **Settings of the phone, not rules**: they block nothing, so turning them off
  isn't a `loosen`, needs no delay, and isn't synced. All off by default.
- **Counter**: a small text over the app, "12 min left", when little is left
  (from 80 %) or always. Only while a budget counts; of several, the one
  closest to its end. Touches go through it. It is drawn by the first
  accessibility service, which still can't see the screen.
- **Reminder**: a notification after every so many minutes in one app without a
  break, that goes away by itself. Only in apps a budget counts, so a book may
  take an hour.
- **Open instead**: up to three apps the user chose, as buttons on pauses and
  block screens. One that is limited itself isn't offered.
- **Turning back**: "Not now" at a pause is counted for the day, and shown at
  the next pause and under Today: "You turned back 3 times today". The core
  counts it (`pause.leave`), as every client has pauses. Only the number is
  kept, for the day, on the device: not where it was.
- **Widget**: screen time today and up to five budgets, the most used first.
  Drawn again once a minute while the screen is on. It shows names of budgets,
  so it isn't offered for the lock screen.

## Alternatives considered
- A share or streak of pauses turned back at: a number to defend invites
  opening an app only to turn back.
- A counter by hidden notification or picture-in-picture: more to keep alive,
  and the service has its window anyway.
- Glance for the widget: one more library for two texts and a bar.

## Consequences
- The core is asked for its status every five seconds while the counter is on,
  and every second at the end of a budget.
