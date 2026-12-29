# 0043 — History: a detailed record, kept for as long as the admin and the user say

- Status: Proposed
- Date: 2026-12-26 (approved by the owner the same day; steps 1 to 3 and 5 built)
- Refined by: [0055](0055-away-log.md) (time away: when it begins and ends, sound that can be seen, budgets)
- Related: [0019](0019-privacy-admin-configurable.md), [0021](0021-precomputed-rollups.md), [0032](0032-control-center-and-local-history.md), [0039](0039-personal-sync.md), [0042](0042-combined-budgets.md), [security-privacy.md §2](../security-privacy.md#2-collection-policy)

## Context
Each device keeps its own hourly screen time for 400 days and shows only
that. The server knows how long each budget was used, not on what. The owner
wants (2026-12-26):

- to look back as far as the account's first day, as fitness apps allow;
- a record as detailed as ActivityWatch's, and every device showing what
  every other device did;
- no fixed limits: the admin decides how much is kept, and the user too.

## How much space it takes
Rates from the owner's ActivityWatch (one Mac, 300 days: 847 window, 584 tab
and 102 AFK records a day) and clockblock (134 hourly rows a day), written to
PostgreSQL 18 in the tables below, indexes included. One device:

| Layer | Rows a day | A year |
|---|---|---|
| **Totals**: time per app and site, per hour | 134 | 6 MB |
| **Detail**: each stretch on an app or site, start and end | 332 | 21 MB |
| Detail with window titles and page addresses | 1431 | about 130 MB |

- Two devices for ten years: about 550 MB without titles, 2.7 GB with them.
  ActivityWatch itself used 97 MB for its 300 days.
- On a device (SQLite), a year of one device's detail is 2.5 MB, and about
  80 MB with titles and addresses (each distinct text stored once, made-up
  data at the rates above). Reading one day of it takes a few ms.
- A phone is assumed to be like the Mac. The Mac's busiest days had up to
  six times the average number of stretches.

Space decides nothing here. Privacy does.

## Decision

### One record, totals worked out from it
Changed by the owner on 2026-12-26, before totals were uploaded; first it was
two layers, with hourly totals stored next to the detail.

- **Detail** is the only record of what was used: a stretch is one app or
  site on one device from start to end, with its title and address; the time
  between is AFK or off (from step 5, away time has its own log, below).
- **Totals** ("how much, on what") are worked out from the stretches when
  reading, as ActivityWatch does, per hour, day, week, month or year. The
  timeline and Screen Time can't disagree, and time on two devices at once
  can be counted once.
- Totals include the visits under a minute that the timeline leaves out.
- If long views turn out slow, totals of past days may be **cached**. A cache
  is never a record: it can be thrown away and rebuilt, and a deletion or a
  late upload clears the days it touches.
- Totals name apps and sites only: of a site its host, or a section that a
  rule names ([ADR 0035](0035-category-includes-templates-site-sections.md)).
- Categories are worked out when reading, as today: a new category also shows
  its past.
- What is in no category is shown as **"No category"** (2026-12-27): its time,
  and the apps and sites to sort, most used first. A browser is left out on a
  device that records its sites: those are what to sort.
- What follows from one record: deleting a stretch lowers Screen Time, Screen
  Time goes back as far as the detail kept, and with detail `off` there is
  none. The delete dialog and the setting say so.
- **History never feeds budgets**; they have their own counters (0042).
  Deleting history gives no time back.
- The hourly totals of before are turned into stretches **once, by hand**, on
  the owner's two devices, the only ones that had any (owner): no code for it
  is kept. Their length is right, their place within the hour is not, and
  their title says so. Then the counters and their `screen_time` table go
  (done on 2026-12-29).

### Away time is a log of its own
Decided by the owner on 2026-12-26, refined on 2026-12-27 after
[comparing with ActivityWatch](../activitywatch-comparison.md); built on
2026-12-29 (step 5, [0055](0055-away-log.md)). Until then a device
recorded nothing while its user was away: that time was lost, a gap didn't say
why it was there, and the minutes before being marked away counted as use. The
timeline had taken the signal made for budgets, without weighing it.

As in ActivityWatch, what was in front and whether someone was there are
recorded apart, and put together when reading:

- **Stretches go on during no input**, as long as the device says what is in
  front. **Locked or screen off ends them**: nobody sees what is behind.
- **Away stretches** have a start, an end and a reason: no input, locked, or
  screen off. No input begins at the **last input**, not when a threshold has
  passed.
- **Recorded from 1 minute** without input, **away from 3 minutes** when
  reading: the second can be changed for the past too.
- **Reading subtracts them**: Screen Time counts what was in front less away
  time. The timeline shows "Away" with the reason; with neither log, the
  device was off, asleep or not running clockblock.
- **Sound without input** shows that someone is there only if it comes from
  something that can be seen: the active tab of a visible browser window, or
  a picture-in-picture video. Then the whole device is not away. Sound from
  other tabs, or from a window that is covered or minimised, is ignored,
  **for budgets too** (any audible tab counted there before). Locked or screen
  off is away, whatever plays.
- **The same sound counts while another app is in use**: its site's time and
  budget run. Otherwise a video beside the work, on a second screen or
  floating, would get around its budget.
- Proposed for finding it, on macOS: the helper says which browser windows can
  be seen and whether one floats, the extension which tabs play sound, the
  core combines them. If one floats and several tabs play, the device is not
  away but no site gets the time. What was tried is in the comparison
  ([floating](../activitywatch-comparison.md#picture-in-picture),
  [visible](../activitywatch-comparison.md#a-video-in-a-visible-window)).
- **Budgets keep counting live**: blocking can't wait to learn that someone
  had left. The last minutes without input are held as **not yet sure**: they
  count for blocking at once, go into the counter at the next input, and are
  dropped if the person was away. A step of its own (5b); until it is built a
  budget can show up to 3 minutes more than Screen Time for each time away.
- What was recorded before stays valid: it has no away time in it. Its gaps
  stay without a reason.
- Away stretches are shared, limited and deleted by period like the others.
  Deleting an app or site leaves them.
- An older app would count time away as use, so the exchange says which form
  a device understands; one that doesn't know away time gets stretches with
  it already cut out.
- Space: the owner's ActivityWatch had 102 AFK records a day.
- When away ends, which source writes the log, and what happens when the
  device sleeps is settled in [0055](0055-away-log.md)
  ([points 2, 5, 6 and 7](../activitywatch-comparison.md#check-of-adr-0043-step-5)
  of the comparison).

### Who decides what is kept
Every limit is a setting: `off`, a length (`90d`, `2y`) or `forever`.

| Setting | Who | Default |
|---|---|---|
| `history.max_detail` on the server | the admin, in the server's configuration | `forever` |
| Detail kept on the server | the user | `forever` |
| Detail kept on this device, of every device | the user, per device | `1y` |
| Titles and addresses in the detail | the user; the admin can refuse them on the server | on |

- **The shorter of the two applies**: the admin's is a maximum, the user
  chooses within it. With `off` devices don't send any.
- **Asked first**: an account sends no history until its user has said yes,
  once, in an app or on the web page. The question shows the defaults above,
  and that titles are part of it, with a switch to leave them out.
  Devices enrolled before were told that apps and sites stay on them. A
  device that joins later follows the account's choice, with what it has
  recorded already; joining says so.
- For a managed user the guardian chooses, once guardianship exists on the
  server (slice 5).
- **Shortening a limit deletes**, so the app says when. It happens a day
  later (a week for the admin's limit), until when the setting can be put
  back. Nothing new is sent meanwhile, if the limit is `off`. When the
  server has deleted, devices delete their copies of each other's too; what
  a device recorded itself follows only its own limit.
- The admin refusing titles stops new ones; those already there stay until
  they are deleted.
- The choices are the account's, versioned and audited like other settings,
  but not part of the rules' bundle: older apps refuse unknown settings there.
- **Deleting by hand**: a period, an app or site, one device's or everything;
  on the server and on every device at its next exchange.

### Exchange
- Separate from `/api/v1/sync`, which must stay small and quick: one request,
  `POST /api/v1/history`, sends and receives
  ([protocol.md](../protocol.md#history-between-devices)). Every 5 minutes if
  there is something, at once after deleting or choosing, and when a timeline
  is opened. What the account chose, and its version, come with every sync:
  no request is made only to ask.
- **State, not increments**, as in 0042: a stretch is known by the log it is
  in, an id its device chose and its start, and only its end moves. Repeats
  and losses don't matter. A **log** is what one installation records; it
  keeps its id when the device leaves and enrolls again, so nothing is there
  twice.
- **Every device has every device's detail**, for as long as its own limit
  says: it asks for what is newer than the last it got, by the account's
  version, 1000 stretches at a time. So any day is there offline. A device
  that keeps more than before gets it from the start again.
- **A deletion is a rule, not a list of rows**: a period, and optionally an
  app or site, a device, or only the titles. It cuts stretches that reach
  over its edges. The server applies it to what it has and to what comes
  later, from devices that were offline meanwhile, until every one of them
  has heard of it; devices apply it to their own and their copies. The order
  they come in makes no difference (property test in `model/src/history.rs`).
- **An epoch** the server can change makes every device send all of its own
  again: when titles or a longer limit are wanted after all, or when the
  server's database came back from a backup (a device then knows a later
  version than the server).
- Every answer carries the limits in force, so a device stops sending what is
  not wanted. The server drops it too.
- Times are on the server's clock (0042), with the device's offset, so a trip
  abroad still shows local time.
- Devices tell the names of their apps: the Mac can't look up
  `com.ichi2.anki`.

### Several devices at once
The timeline shows all devices or one of them. A total over all of them
counts time at once once, from the stretches. A browser steps back only for
the sites of its own device. Screen Time adds up the same way: one device or
all of them.

### Who sees it
- The account's own devices, and its user on the web page.
- Others only through grants (`view_usage`, `view_details`), audited, with
  slice 5. Until then nobody.
- Whoever runs the server can read its database. The question says so.

### Titles and addresses
In the first version (owner, 2026-12-26): a tracker without them says
little, and rules on parts of a site build on addresses. This changes the
default of [ADR 0019](0019-privacy-admin-configurable.md) from off to on:
locally they never leave the device, and the server gets them only after the
question. They are the most private data there is, so:

- **Browser**: the extension sends the tab's title and address. The address
  loses what follows `?` and `#`, and any user name: tokens and searches
  live there. A page that is loading has its address for a title: dropped.
- **Whole addresses** of sites the user lists (owner, 2026-12-26): what
  follows `?` says which video it was on YouTube. By site and not one
  switch for all, so login pages stay cut. None by default.
- **Private windows** give neither title nor address, but the site is
  recorded, counted and limited as anywhere, if the browser lets the
  extension run there.
- **macOS**: window titles need the Accessibility permission, which the user
  gives in Settings; without it only apps are recorded. A browser's window
  title is never kept, since it can't be told from a private window's.
- **Android**: apps only. The service deliberately can't see screen contents
  ([ADR 0031](0031-android-mechanism.md)), and that stays.
- Titles that differ only in a counter or a spinner in front ("(3) Inbox")
  are one stretch.
- Decided on 2026-12-27, not built: **how often a changing title begins a new
  stretch** is a setting (proposed: at most once a minute), and so is a **list
  of apps and sites recorded without title and address** (empty by default).
- Sources send them only while the core wants them: its answer to each
  report says so. The core cleans them again, whatever the source did.
- Turning titles off stops recording them; the ones already there can be
  deleted, also alone. Deleted texts are overwritten in the file.
- Rules, budgets, `status` and what is synced keep seeing only the host or
  section (0035). The daemon's log and audit never contain a title.

### On the device (step 1)
- `core/src/engine/timeline.rs`: a report's time extends the stretch with the
  same source, target, title and address, or begins one. Under a second is
  flicking past: not kept, and what surrounds it stays one stretch.
- The timeline shows **blocks**: the same app or site in a row, breaks of up
  to two minutes included, with its titles by time. Visits under a minute
  are left out until asked for, and their sum is shown.
- A browser is left out where the extension's sites cover its time.
- `timeline.get`, `timeline.settings`, `timeline.configure` and
  `timeline.delete` ([protocol.md](../protocol.md)) serve the Mac, the phone and
  `clockblockctl timeline`. What a device keeps is its own setting, applied
  at once: neither a rule nor a change request.

### Steps
Each is usable on its own:
1. Devices record detail and show a timeline of their own day. Built.
2. The question, uploading, limits, deleting. Built, for detail.
3. Every device shows all devices. Built.
4. Totals from the detail: Screen Time on the devices, of one or all of them,
   and the web page, any day since the first, by day, week, month and year.
   Built on the devices. Two full days were counted both ways and agreed
   within 0.11 %, the timeline a few seconds an hour lower, as it leaves out
   visits under a second; the hourly counters are gone since. The web page is
   next.
5. The log of away time. Before the web page, which reads the same way. With
   it the sound rule, for budgets too. Built ([0055](0055-away-log.md)).
   5b. Budgets hold the last minutes without input as not yet sure. Built.
6. Import from ActivityWatch, for the time before clockblock. Done once by
   hand for the owner on 2026-12-26; there is no importer in the repo. Time
   away was cut out, so those gaps have no reason. Its AFK events can still
   become away stretches after step 5. Time away with a tab playing sound was
   kept, as devices did then: at most about 23 of the 1 800 hours would not
   count by the new rule for sound.

## Alternatives considered
- Hourly totals as a second record, uploaded too (the first decision): they
  survive deleting and limiting detail, and a year's view reads less than
  120 000 rows per device. But two records can disagree, need two
  limits and two exchanges, and hourly sums can't tell time on two devices at
  once. Reading can be cached instead.
- Only recording while someone is there (as built first): less to store, but
  what counts as away can't be changed for the past, and gaps say nothing.
- Totals only in the budgets' counters: nothing on what has no budget.
- A year of detail on the server by default, two weeks on devices: less to
  lose if either is broken into. The owner prefers looking back without
  limits; each is one setting away.
- Whole addresses everywhere, without parameters that look like secrets: no
  list of those is ever complete.
- Titles as a third layer with a length of its own: one more thing to
  explain, for a choice few would make differently.
- End-to-end encryption, so the server can't read history: the web page and
  views granted to others would need the keys, and losing them loses
  everything. Could be offered per account later.
- Sending with every sync: 30 s old instead of 5 min, for ten times the
  requests with something in them.
- Reading ActivityWatch's database continuously: two programs to install; the
  import takes what is there.
- Partitioning by month (server.md §2): made for far more rows; an index and
  a nightly delete do for some hundred thousand rows a year per person.

- Devices keep only their own detail and read the others' from the server
  when looked at (the first plan for old days): nothing offline, for 2.5 to
  130 MB a year.
- Deleted stretches kept as empty rows, one by one: a deletion would not
  reach a stretch still on a device that is offline.

## Consequences
- The server learns which apps and sites were used, and when. Today it does
  not (0042); security-privacy.md changes with step 2.
- Backups of the server become a record of people's days: they need the same
  care, and keep what was deleted until they expire. The docs for admins must
  say so.
- `upload.raw_events` in security-privacy.md, on by default, is replaced by
  the question.
- A year of detail on a phone includes the Mac's titles: whoever unlocks the
  phone can read them.
- On the Mac, an update signed ad hoc loses the Accessibility permission;
  signing with one's own certificate keeps it
  (`CLOCKBLOCK_SIGN_IDENTITY`, `clients/macos/build.sh`).
- A device that is never seen again would hold up forgetting old deletions:
  revoking it ends that.
- A deletion made while the server can't be reached waits on the device. If
  the device leaves then, the server keeps what was deleted; leaving says so.
- A child who can delete history can hide Screen Time: who may delete on a
  managed account is decided with slice 5 (Q16).
- One endpoint, five tables on the server, an hourly job that deletes.
