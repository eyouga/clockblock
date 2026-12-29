# 0046 — Earned time, and an API for other apps to report progress

- Status: Accepted (2026-12-29, owner: "let's build all of this"; the points marked *owner* are theirs, *Open* is still open)
- Date: 2026-12-29
- Built: steps 1 (earning by time) and 2 (results, with an Anki add-on). Step 3
  checked on 2026-12-29: AnkiDroid doesn't tell enough. Other apps only get its
  notes, and only with the right to read and change all of them. Cards answered
  on the phone count through the add-on once Anki has synced, and time in
  AnkiDroid by step 1. Step 4 (kept time) is built as [0053](0053-kept-time.md)
- Related: [0009](0009-overuse-report-or-debt.md), [0029](0029-local-ipc-json-rpc.md), [0042](0042-combined-budgets.md), [budgets.md](../budgets.md), [rules.md](../rules.md), [android-blockers.md](../android-blockers.md#other-apps-an-api)

## Context
The owner wants useful things to earn time on others: Anki cards, Duolingo or
maths give time on Instagram. Time spent in an app is already counted.
Results, such as cards done, are known only to the app itself, so it has to
tell clockblock.

Curbox has an API for apps the user approved. They can start and stop focus,
switch blocks on or off, read usage, and offer conditions for unlocking
("finish 20 cards"). It ships no connection to Anki. (Read on GitHub on
2026-12-27, not run.)

## Decision

### Earning rules
- **Every N results give M minutes** (*owner*), on one budget. A goal is a
  large N, a rate is N = 1. It repeats until a **daily cap**. Results short
  of the next N are shown: "14 of 20".
- The same shape works for time: every N minutes in Anki give M minutes. That
  side needs no API and can come first.
- **Whether earned time ends with the day is the user's choice** (*owner*),
  per earning rule. Default: it ends.
- **Kept time has a fixed maximum** (*owner*), per earning rule. Default:
  1 hour. At the maximum, further results earn nothing, and the app says so
  before the user does them for nothing.
- **A rule of its own**, type `earning`, that names its budget by id:
  `{budget: social, targets: […], every: 10m, gives: 5m, at_most: 30m}`. So it
  has a direction, waits and is approved like any other rule, and its useful
  time is counted and synced by the counters budgets have (0042).
- "Day" is **the budget's window**: on a weekly budget, what is earned lasts
  the week and `at_most` is for the week. A budget and what earns on it never
  reset at different times.
- Adding an earning rule, a better ratio, a higher cap or maximum, and keeping
  time after the day are each a `loosen`; the opposite is a `tighten`.
  Earning by an existing rule is neither.
  Two rules are compared by what they give for every amount of useful time:
  20 min for 10 is a `tighten` of 10 min for 5.
- Earned time raises that budget's limit only. Schedules, focus and other
  budgets still hold: most restrictive wins.

### Counting
- What is stored and synced is the **count of results**, per device and
  earning rule, not minutes. It only grows, so it merges like a budget counter
  (0042): it is one, with a millisecond for each result.
- Devices are **added up before dividing by N**: 10 cards on the Mac and 10 on
  the phone reach a goal of 20.
- Earned time counts on all the user's devices, whichever one it came from.
- Kept time also needs what was spent of it. Proposed: one ledger with debt
  (0009), of plus and minus on a window's limit, designed together.

### The API: reports in, nothing else
- One method in the core, `progress.report`: source, token, and the ids of
  results. Each id counts once, so an app that isn't sure sends it again. It
  answers how far along the next earned time is, so the app can show it.
- Ids are known per device. **An app that has the same results on several
  computers is connected on one of them**, or they count once for each.
- A result counts in the window it is reported in.
- An app can't switch rules off, start a bypass, change a budget, or say what
  its results are worth. Otherwise the API is a way around the rules. A faulty
  or lying app earns no more than the cap.
- **Reading usage is left out**: earning doesn't need it, and usage is
  private. If a launcher or home automation needs it one day, it is a
  permission of its own.
- **A source is approved by the user**, by name, on one device, with a fixed
  unit. Approving is a `loosen`, removing a `tighten`. It asks with
  `progress.ask` and gets its token then, once. While approved, nobody can ask
  under the same name.
- In the rule, results stand in place of targets:
  `{budget: social, results: {source: anki, unit: cards}, every: 20, …}`.
- Android: a bound service that checks the caller's package and signature.
  Desktop: the daemon's socket (0029), with a token per source. The token
  keeps one app from reporting as another. It is no protection from a program
  that runs as the user and means harm: the socket lets those approve
  themselves, as it lets them do all the user can.

### Steps
1. Earning by time, ending with the day.
2. `progress.report` and approval on the desktop, with an Anki add-on as the
   first source.
3. The same on Android, if AnkiDroid tells enough about cards done (to be
   checked).
4. Kept time, with the ledger.

## Alternatives considered
- Rate and goal as two kinds of rule: the same thing with another N.
- Apps report minutes earned: then the app decides what its work is worth.
- Curbox's way, asking the other app at the block screen: only works on the
  device where the work was done, and gives a yes or no, not a count.
- No maximum on kept time: a week of cards becomes one long evening.
- clockblock reading Anki's data itself: a connector to maintain per app, with
  access to far more than a count.

## Open
- Default N, M and daily cap: by trying it with Anki.
- Whether results short of the next N carry over to the next day.
- Later, if something needs it: starting focus from another app (it only
  tightens), and conditions ("opens once 20 cards are done today"), the same
  counts read as a kind of `friction`.

## Consequences
- Limits are no longer fixed for a window: everything that shows "time left"
  must include what was earned, and a budget that was used up can open again.
- A client that predates this can't read the rule. Up to 0.0.6 it then stops
  syncing until it is updated, and keeps the rules it had. From this version
  on it keeps syncing the others, says what it can't read, and blocks earlier.
  That is the safe side.
- A server that predates it refuses the rule: update the server first.
