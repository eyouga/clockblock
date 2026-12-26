# 0043 — History: totals and detail, kept for as long as the admin and the user say

- Status: Proposed
- Date: 2026-12-26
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
- On a device (SQLite), two weeks of one device's detail are 0.1 MB, a year
  2.5 MB.
- A phone is assumed to be like the Mac. The Mac's busiest days had up to
  six times the average number of stretches.

Space decides nothing here except for titles. Privacy does.

## Decision

### Two layers
- **Totals** answer "how much, on what" for any day since the first.
- **Detail** answers "what was I doing at 15:40". A stretch is one app or
  site on one device from start to end; the time between is AFK or off.
- Both name apps and sites, not pages. Of a site only its host, or a section
  that a rule names ([ADR 0035](0035-category-includes-templates-site-sections.md)).
- Categories are worked out when reading, as today: a new category also shows
  its past.
- History never feeds budgets; they have their own counters (0042).

### Who decides what is kept
Every limit is a setting: `off`, a length (`90d`, `2y`) or `forever`.

| Setting | Who | Default |
|---|---|---|
| `history.max_totals`, `history.max_detail` on the server | the admin, in the server's configuration | `forever` |
| Totals kept on the server | the user | `forever` |
| Detail kept on the server | the user | `1y` |
| Detail kept on this device, of every device | the user, per device | `14d` |

- **The shorter of the two applies**: the admin's is a maximum, the user
  chooses within it. With `off` devices don't send that layer at all.
- **Asked first**: an account sends no history until its user has said yes,
  once, in an app or on the web page. The question shows the defaults above.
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
Not in the first version. They need more than a setting: the Mac app would
need the Accessibility permission to read window titles, Android's service
deliberately can't see screen contents
([ADR 0031](0031-android-mechanism.md)), and they hold the most private data
there is (subjects of messages, searches). Later as a third layer, `off`
unless both the admin and the user turn it on, with a length of its own. The
browser extension could go first.

### Steps
Each is usable on its own:
1. Devices record detail and show a timeline of their own day.
2. The question, uploading, limits, deleting.
3. Every device shows all devices.
4. The web page: any day since the first, by day, week, month and year.
5. Import from ActivityWatch, for the time before clockblock.
6. Titles, if still wanted.

## Alternatives considered
- One layer of events, totals worked out from them: a year's view would read
  120 000 rows per device, and limiting detail would lose the totals.
- Detail for ever by default: cheap (21 MB a year), but a minute-by-minute
  record of years is a lot to lose if a server is broken into. One choice
  away.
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
- Two endpoints, two tables on the server, one on devices, one job that
  deletes.
