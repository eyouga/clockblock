# 0043 — History: totals and detail, kept for as long as the admin and the user say

- Status: Proposed
- Date: 2026-12-26 (approved by the owner the same day; step 1 built)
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

### Two layers
- **Totals** answer "how much, on what" for any day since the first.
- **Detail** answers "what was I doing at 15:40". A stretch is one app or
  site on one device from start to end, with its title and address; the time
  between is AFK or off.
- Totals name apps and sites only: of a site its host, or a section that a
  rule names ([ADR 0035](0035-category-includes-templates-site-sections.md)).
- Categories are worked out when reading, as today: a new category also shows
  its past.
- History never feeds budgets; they have their own counters (0042).

### Who decides what is kept
Every limit is a setting: `off`, a length (`90d`, `2y`) or `forever`.

| Setting | Who | Default |
|---|---|---|
| `history.max_totals`, `history.max_detail` on the server | the admin, in the server's configuration | `forever` |
| Totals kept on the server | the user | `forever` |
| Detail kept on the server | the user | `forever` |
| Detail kept on this device, of every device | the user, per device | `1y` |
| Titles and addresses in the detail | the user; the admin can refuse them on the server | on |

- **The shorter of the two applies**: the admin's is a maximum, the user
  chooses within it. With `off` devices don't send that layer at all.
- **Asked first**: an account sends no history until its user has said yes,
  once, in an app or on the web page. The question shows the defaults above,
  and that titles are part of it, with a switch to leave them out.
  Devices enrolled today were told that apps and sites stay on them.
- For a managed user the guardian chooses, once guardianship exists on the
  server (slice 5).
- **Shortening a limit deletes**, so the app first says how much and from
  when. It happens a day later (a week for the admin's limit), until when
  the setting can be put back.
- The choices are the account's, versioned and audited like other settings,
  but not part of the rules' bundle: older apps refuse unknown settings there.
- **Deleting by hand**: a period, an app or site, or everything; on the
  server and on every device at its next sync.

### Exchange
- Separate from `/api/v1/sync`, which must stay small and quick:
  `POST /api/v1/history` every 5 minutes and when the device comes back
  online, `GET /api/v1/history` to read.
- State, not increments, as in 0042: a total is the hour's time so far, a
  stretch is known by device, start and target, and only its end moves.
  Repeats and losses don't matter.
- Every answer carries the limits in force, so a device stops sending what is
  not wanted. The server drops it too.
- A device asks for the other devices' detail since the last row it has, and
  keeps it for its own limit. Older days, and other devices' totals, are read
  from the server when looked at; offline, the app says what is missing.
- Times are on the server's clock (0042), with the device's local day, hour
  and offset, so a trip abroad still shows local time.
- The first upload carries the totals the device still has (400 days at
  most). That limit becomes a setting too.

### Several devices at once
Lists show each device. A total over all of them counts time at once once:
from the stretches where there is detail, otherwise at most 60 minutes per
hour.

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
- Deleting removes detail only; the hourly totals follow with step 2.

### Steps
Each is usable on its own:
1. Devices record detail and show a timeline of their own day. Built.
2. The question, uploading, limits, deleting.
3. Every device shows all devices.
4. The web page: any day since the first, by day, week, month and year.
5. Import from ActivityWatch, for the time before clockblock.

## Alternatives considered
- One layer of events, totals worked out from them: a year's view would read
  120 000 rows per device, and limiting detail would lose the totals.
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
- Two endpoints, two tables on the server, two on devices, one job that
  deletes.
