# 0052 — During focus: Do Not Disturb, and black and white

- Status: Accepted (2026-12-29, owner: "let's build all of this", about [android-blockers.md](../android-blockers.md))
- Date: 2026-12-29
- Built: Android 10 and newer; black and white from Android 15
- Related: [0050](0050-extras-of-the-phone.md)

## Context
A focus rule blocks everything but a few apps, but the phone still rings and
its colours still call. Curbox and Nudge turn on Do Not Disturb, hold back
notifications, and take the colour out of the screen. For the colours they
need a permission that is given from a computer (`WRITE_SECURE_SETTINGS`), and
for notifications one to read them all.

## Decision
- **One mode of ours that Android runs** (`AutomaticZenRule`), on while a focus
  rule is on. It needs one access, to Do Not Disturb, given on the phone, and
  no notification is ever read.
- **Two switches in the phone's settings**, off by default: Do Not Disturb, and
  a black and white screen (`ZenDeviceEffects`). They block nothing, so they
  aren't part of the rules and aren't synced, like the
  [other extras](0050-extras-of-the-phone.md).
- **What comes through is the phone's own setting**: favourites, repeated calls,
  apps. Clockblock has no second list.
- **Someone who ends the mode by hand keeps it off** until the next focus. The
  blocks of the rule stay.
- **The core says when focus next begins or ends** (`focus_changes_in_secs` in
  the status), and an alarm wakes the phone for it. It may be some minutes late
  while the phone lies still: exact alarms need another permission, for little.

## Alternatives considered
- Holding notifications back and handing them over later: Clockblock would read
  every message to do what Do Not Disturb does without.
- A grey layer over the screen: takes no colour out, only covers it.
- Switches in each focus rule: a rule is shared between devices, and only
  phones can do this. Can come if someone wants quiet for one rule only.

## Consequences
- Macs and iPhones let no app turn their focus on. There, the reverse is
  possible: their focus could turn on ours.
