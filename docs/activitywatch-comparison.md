# clockblock and ActivityWatch compared

How the two handle the features they share, what each way costs, and what to
do about it. Research only: decisions belong in the ADRs.

- Read on 2026-12-26, from source and not from memory. ActivityWatch ("AW")
  at the commits listed under [Sources](#sources), all from that day; its
  latest release was v0.14.5 (2026-12-21). Its AFK logic is the same in both.
  Where the release differs, the text says so.
- clockblock at `d10882d`. Since then the away log, the rule for sound and
  budgets that drop the last minutes were built
  ([ADR 0055](adr/0055-away-log.md), 2026-12-29): "today" below is before that.
- Nothing was run or measured, on either side, except
  [picture-in-picture](#picture-in-picture). Points that are conclusions
  from reading code, not something the code states, are marked *(inferred)*.

[Recording](#1-recording) · [Away time](#2-away-time) ·
[Categories](#3-categories) · [Sync](#4-sync) ·
[Timeline and Screen Time](#5-timeline-and-screen-time) ·
[Decisions](#decisions-for-the-owner)

## In short

| | ActivityWatch | clockblock | Recommendation |
|---|---|---|---|
| Record | Events in one bucket per watcher, put together by queries | Stretches, one log per device | Keep ours |
| Mac windows | System notifications, plus a poll every 10 s | App switches notified, title polled every 1 s | Keep ours |
| Merging | A gap up to the *pulsetime* is filled in (1 min on the Mac, 80 s in the browser) | Only time that was observed, gaps under 1 s | Keep ours |
| Titles that tick | Browser: one a minute | Every change of 1 s or more is a row | **Take AW's idea**, in the core |
| Private windows | Depends on the browser; Zen and Firefox are recorded | Site only, never title or address | Keep ours |
| Leaving things out | By app, by title, by rule | All titles or none | **Add a list** |
| Away | A log of its own, subtracted when reading | Not recorded (ADR 0043 step 5 adds it) | **Build step 5**, with the changes below |
| Minutes before being marked away | Not use | Use | **Follow AW** |
| Sound while away | The active tab of the browser in front | Any tab, even with the screen locked | **Follow AW**, and count videos that can be seen (decided) |
| Categories | One per event, by regex on app and title | Several per app or site, by app, domain and path | Keep ours; **show what has no category** |
| Sync | A folder that another program syncs | Our server | Keep ours |
| Time on two devices at once | Given to the first device only | Total counts it once, each app keeps its own | Keep ours |
| Timeline | Up to 31 days, zoom, filters, editing | One day, blocks with titles | Keep ours; **add a filter and larger views** |

## 1. Recording

### How ActivityWatch does it

**Model.** A bucket per watcher and host; an event is a start, a duration and
free JSON ([docs][aw-model]). The database has buckets, events and a
key-value table, no totals ([schema][aw-schema]). I found no setting that
deletes old events.

**Heartbeats.** Watchers send "this is in front now". The server extends the
last event if the data is identical and the heartbeat comes within the
*pulsetime* of its end; otherwise it begins a new one
([heartbeat.rs][aw-heartbeat]). So the time in between is assumed, not seen.
When reading, `flood` closes the gaps that are left, up to 5 s: same data is
joined, different data meets in the middle ([flood.rs][aw-flood],
[default][aw-flood-default]).

**Mac windows** ([macos.swift][aw-mac], [macos_state.swift][aw-mac-state]).
- The Accessibility API notifies of a new focused window or title; a poll
  every 10 s is the safety net.
- After a switch it reads again at 0.25, 1 and 3 s, because the first read
  can still show the previous window.
- Over 60 s without a heartbeat stays a gap. That was merged on 2026-12-26
  ([#188][aw-188]): v0.14.5 can still credit a whole sleep to the last window.
- App (by its display name), title, and for browsers the address, through
  scripting (Chrome, Safari) or the accessibility tree (Firefox, Zen).

**Browser** ([heartbeat.ts][aw-web], [config][aw-web-config]).
- Tab switches, address, title and sound changes, and once a minute;
  pulsetime 80 s.
- Stores the whole address with its query, title, `audible`, `incognito` and
  the number of tabs. An option keeps only the host.
- A change of title alone is sent at most once a minute per tab and address,
  except in the first 5 s of a page.
- Reports the active tab even when the browser isn't in front. Queries then
  cut it to the time the browser's window was ([queries.ts][aw-queries],
  `browserEvents`).

**Android** ([SessionParser][aw-android-parser], [alarm][aw-android-alarm]).
Reads the system's own usage history afterwards, about once an hour or when
opened. Nothing is lost if the app is killed. Addresses come from an
accessibility service, media titles from notifications.

**Private windows** ([macos.swift][aw-mac], [docs][aw-filtering]).
- Chrome incognito on the Mac: recorded without app or title.
- Safari and Firefox-based browsers, **Zen included**: title and address are
  recorded; the source says it can't tell. The user can exclude titles by
  pattern.
- Extension: if allowed in private windows, it stores title and address,
  marked `incognito`.

**Leaving things out.** `exclude_apps` and `exclude_titles` in the window
watcher; rules on the server that drop or redact, for any watcher.

**If the server is down**, watchers queue heartbeats and send them later.

### How clockblock does it

- **Sources report** what they show on every change and every 5 s
  ([main.swift:247](../clients/macos/Sources/main.swift),
  [background.js:157](../clients/browser/background.js),
  [ActivityService.kt:145](../clients/android/app/src/main/java/org/clockblock/android/ActivityService.kt)).
  The Mac helper also compares the title every second.
- **The core keeps time**: each second it extends the stretch with the same
  source, target, title and address
  ([timeline.rs:237](../core/src/engine/timeline.rs)). A tick counts for at
  most 5 s and a source for 20 s after its last word
  ([engine.rs:90](../core/src/engine.rs)), so sleep is never use.
- **Under a second is not kept.** Counters and spinners in front of a title
  are removed (`clean_title`).
- **Addresses** lose user name, query and fragment, except for sites the user
  lists. A browser's window title is never kept; the extension reports tabs,
  and for private windows only the site.
- **Android**: the app in front, live, from the accessibility service. No
  titles or sites.
- Written every 15 s (Android: every minute, and when the screen goes off).
  If the daemon isn't running, reports are lost.

### Pros and cons

**ActivityWatch**
- \+ Watchers are small and independent; a new one needs no change elsewhere.
- \+ Raw data: a better query also improves the past.
- \+ Survives a restart of the server, and on Android of the app.
- \+ Reads addresses in Chrome and Safari without an extension.
- − Assumes time it didn't see. Its fixes for sleep, order of events and
  overlaps are workarounds for that.
- − Every reader must repeat the same long query: the web UI and the Python
  client each have their own copy.
- − Private windows are recorded in Firefox-based browsers and Safari.

**clockblock**
- \+ Only counts what was observed, from one clock.
- \+ Blocking needs the live state anyway; recording uses the same.
- \+ Private by default: queries, user names and private windows stay out.
- \+ Real app ids, so rules and history name the same thing.
- − A title that ticks (a timer, a price, a progress figure) writes up to a
  row a second, up to 3600 an hour, and each is synced *(inferred)*.
- − No way to leave out one app or site: titles are on or off for all.
- − Time is lost while the daemon restarts, or when Android stops the service.
- − A browser without the extension is only an app.

### Is there a better way?

- **Ticking titles.** AW limits them in the browser only. In the core one
  rule covers every source: if the title of the same app and address changed
  more than, say, 10 times in a minute, keep the last one until the minute is
  over. Switching documents by hand stays under that.
- **Leaving out.** A list of apps and sites whose titles and addresses are
  never kept (a password manager, a bank). Unlike AW's patterns, it needs no
  knowledge of how a title is worded. Time still counts, so budgets work.
- **Android.** Live for blocking, and the system's usage history to fill what
  was missed. Needs the "usage access" permission; ADR 0031 already planned
  it as a cross-check. Later.
- **Notifications for Mac titles** would save a small read a second. AW needs
  several hundred lines and many fixes for it. Not worth it.

### Recommendation

Keep our recording. Add the limit on ticking titles, best before more history
is shared, then the list of apps and sites left out.

## 2. Away time

### How ActivityWatch does it

**Detection** ([afk.py][aw-afk], [config.py][aw-afk-config]).
- Every 5 s it asks how long ago the last input was. Away from 180 s; the
  user can change it in a file.
- **Locked means away at once**, on macOS and Windows; not on Linux yet.
- On the Mac it takes the smaller of two idle times, because one of them can
  freeze after switching users ([macos.py][aw-afk-mac]). v0.14.5 doesn't yet.

**The minutes before.** They are never use, and nothing has to be taken back:
the "not away" event only reaches to the *last input*. On turning away, the
away event starts at the last input too. If it was the lock, it starts at the
lock.

**Coming back** ends it at the first input. After an unlock without input
(face, watch), at the unlock; and a later "last input" may not reach back
before it. AW stored events out of order until it did this.

**Asleep.** Not known as such. If nobody has touched anything on waking, the
away event is extended over the sleep; if waking was an input, it stays a gap
*(inferred)*.

**The log** has `afk` and `not-afk`, no reason.

**Android** has two recordings ([ScreenStateWatcher][aw-android-screen]):
the app session ends when the screen goes off, and a separate bucket has
screen on or off and lock screen shown or hidden. The usual query doesn't use
the second; all app time counts as active.

**When reading** ([queries.ts][aw-queries], `canonicalEvents`):

1. `present` = the not-away events;
2. plus windows matching a pattern the user sets (`Zoom Meeting|…`);
3. plus time when **the active tab played sound and the browser was in
   front**;
4. windows and tabs are cut to `present`.

No away log at all therefore means no time at all.

**The lock screen** is recorded as an app, `loginwindow`; its time shows up
where the away log has a hole ([#85][aw-85], open).

### How clockblock does it today

| | Away when | Exception |
|---|---|---|
| Mac | 180 s without input, screen asleep or locked | none |
| Browser | not `active` for `browser.idle`, 180 s | any tab playing sound |
| Android | screen off or locked | none |

- Nothing is recorded while away, for the timeline and budgets alike
  ([timeline.rs:602](../core/src/engine/timeline.rs),
  [engine.rs:628](../core/src/engine.rs)).
- The 3 minutes before count. The owner's ActivityWatch had 102 AFK records a
  day; about half are away, so that is **up to 2½ hours a day** too much
  *(a rough upper bound, not measured: short and locked ones cost less)*.
- With the browser not in front, **any** tab playing sound counts as use of
  its site, also while someone works in another app, is away, or has locked
  the screen. With the browser in front and someone there, only the active
  tab counts. So music in a background tab counts or not depending on which
  window is in front.

### Pros and cons

**ActivityWatch**
- \+ Exact to the last input.
- \+ What counts can be changed afterwards, for the past too.
- \+ Says when someone was away.
- − No reasons: a gap can be sleep, power off or a crashed watcher.
- − The threshold is fixed when recording.
- − Reading a long page without touching anything is "away" (so with us).

**clockblock today**
- \+ Simple, little to store, and right for blocking.
- − Too much time, as above.
- − A gap says nothing, and can't be corrected later.

### Is there a better way?

Yes, in three places:

1. **Only "no input" needs two logs at once.** Locked or with the screen off,
   nobody sees what is in front. Ending the stretch there, as AW does on
   Android, avoids AW's `loginwindow` problem and leaves less to subtract.
2. **Threshold when reading.** Record from 1 minute without input, and ignore
   away stretches shorter than 3 minutes when reading. The threshold can then
   be changed for the past as well. AW can't do that.
3. **Budgets can be right too, without waiting.** After some seconds without
   input, a budget holds the time as *not yet sure*: it counts for blocking
   at once, but goes into the counter only at the next input, and is dropped
   at 3 minutes. The counter still only grows (ADR 0042). AW has no budgets
   to compare with.

## Check of ADR 0043, step 5

**Right, and the same as AW:** two logs put together when reading; no input
begins at the last input; the threshold of 3 minutes; budgets apart.

**Better than AW:** reasons. And subtracting away time instead of cutting to
"present" time: with no away log, old history keeps counting instead of
vanishing.

**To change or add:**

| # | The ADR says | Problem | Proposed |
|---|---|---|---|
| 1 | Stretches go on while away | Locked or screen off, nothing is in front that anyone sees; on the Mac it would be `loginwindow` *(inferred from AW's reports)* | They go on only for *no input*. Locked and screen off end them |
| 2 | Only where *no input* begins | Lock and return are open, and that is where AW had its errors | Locked and screen off begin when they happen, and end *no input* if it was running. Away ends at the first input, or at the unlock if there was none. *No input* never begins before the last return |
| 3 | Sound counts while away, as for budgets | Music in a background tab, screen locked, would be hours of Screen Time | Sound counts only during *no input*, and only from the active tab of the browser in front |
| 4 | Away time is not taken from a stretch that was playing | The site keeps its time, but the browser app, reported by another source, loses it | As in AW: time with such sound is *not away* for the whole device |
| 5 | Nothing on who writes the log | The Mac helper and the browser each detect idle; two logs of one person can disagree | One writer per device: the Mac helper or the Android service. The browser only if there is no other |
| 6 | Nothing on how it is extended | If ticks extend it, it stops when the device sleeps. On Android that is most of the night: a gap without a reason | It lasts until someone is back, sleep included. If clockblock stopped meanwhile, it ends at the last write |
| 7 | A gap in both logs: off, asleep or not running | With 6, sleep mostly falls under *screen off* or *locked* | Off, not running, or asleep without the screen going off first |

**What the build must not miss:** today sources hold back what step 5 needs.
The Mac helper sends no title once idle
([main.swift:255](../clients/macos/Sources/main.swift), and line 272), and
the browser sends no tab unless it plays. Without a change every *no input*
would split the stretch and lose its title. The reports must still say
"idle", for the budgets.

**Also worth taking from AW:** its fix for the idle time that freezes. Ours
reads one counter ([main.swift:58](../clients/macos/Sources/main.swift)). Only
matters on a Mac with several users; a small follow-up.

## For the import from ActivityWatch (step 6)

Done once by hand on 2026-12-26, with no importer in the repo. For whoever
writes one: most events map onto our logs, these don't directly:

| In ActivityWatch | Needed |
|---|---|
| Mac apps by display name ("Zen Browser") | A lookup to the bundle id; removed apps need a manual entry |
| Time in neither `afk` nor `not-afk` | AW doesn't count it, we would. Import it as away, or cut the windows there |
| Tabs recorded while the browser wasn't in front | Cut to the time its window was in front |
| Private tabs (`incognito`), and private windows of Zen by title only | Drop title and address; the second can only be found by the wording |
| Whole addresses with queries | Clean them as ours |
| Window titles of browsers | Drop: we never keep them |
| `loginwindow` | Drop |
| No time zone ([docs][aw-model]) | Assume one, or ask for trips |
| Events of no length, small overlaps | Drop under 1 s; run AW's `flood` rule first |
| Windows credited with a whole sleep (before #188) | Mostly under `afk`; what isn't can't be told apart |
| `audible` | Our sound flag, if the browser was in front |
| Number of tabs, profile, tab group, Android class name | No place for them: dropped |

## 3. Categories

### How ActivityWatch does it
- A category has a path (`Work > Programming`) and one regex. The regex is
  tested on all text of the event, or on chosen fields such as `app`,
  `title` ([classify.rs][aw-classify]).
- An event gets **one** category: the deepest that matches, unless a rule has
  a priority of its own. Otherwise it is `Uncategorized`.
- Worked out when reading, so a new category also covers the past.
- Colours, a score per category, and ready-made defaults
  ([classes.ts][aw-classes]).

### How clockblock does it today
- Matchers by app id and by domain with an optional path; categories can
  include others and leave things out
  ([category.rs](../model/src/category.rs), [ADR 0035](adr/0035-category-includes-templates-site-sections.md)).
- A target can be in **several** categories.
- The same categories serve rules, budgets and Screen Time. Also worked out
  when reading ([screentime.rs](../core/src/engine/screentime.rs)).
- Ready-made templates by topic and service, copied and then editable.

### Pros and cons

**ActivityWatch**
- \+ Titles tell more: a terminal running vim, one project's windows.
- \+ One category per event, so categories add up to the total.
- \+ Says what has no category yet.
- − A regex on titles is wrong easily: `reddit` also matches an article about
  Reddit. AW's own defaults needed word boundaries so that vimeo.com is not
  Vim.
- − Not usable for blocking: a page could leave a category by its title.
- − Phone events have no title, so title rules do nothing there.

**clockblock**
- \+ Exact, the same on Mac, phone and browser, and safe to block on.
- \+ Screen Time and budgets mean the same by "Social".
- − Can't split one app, or one site beyond its paths.
- − Overlapping categories add up to more than the total.
- − Screen Time doesn't show what has no category *(none found in the Mac
  and Android apps)*.

### Is there a better way?
- **"No category" in Screen Time**, with a button to put each app or site in
  one. AW's idea, and the "Add to category" menu is there already.
- **Title rules for reading only**: a label on the timeline and in Screen
  Time that no rule or budget can use. It gives AW's detail without making
  blocking depend on titles, but adds a second kind of category to explain.

**Recommendation:** keep ours, add "No category" now. Title labels only if
the timeline is missed for one app, such as the terminal.

## 4. Sync

### How ActivityWatch does it
- `aw-sync` writes a device's buckets to a SQLite file in a folder, and reads
  the files of the others. Moving the folder is left to Syncthing, Dropbox
  and the like ([README][aw-sync-readme]).
- Each device writes only its own file, so there are no conflicts.
- Others' buckets are copied in as `…-synced-from-<device>`.
- Its README says it is not "click and play" yet, isn't on by default, and
  that the background mode doesn't read what Android writes.
- **Not synced**: settings (so categories neither) and deletions. Edits
  only within 7 days.

### How clockblock does it today
- Rules, categories, budgets and history go through the user's own server
  ([ADR 0039](adr/0039-personal-sync.md), [0042](adr/0042-combined-budgets.md),
  [0043](adr/0043-history.md)).
- History: every device gets every device's, a deletion reaches all of them,
  and limits on what is kept apply everywhere.

### Pros and cons

**ActivityWatch**
- \+ No server to run; the user picks who carries the files.
- \+ Simple rule: one writer per file.
- − Deleting on one device leaves the copies on the others.
- − Two programs to set up, and nothing tells when the other one is stuck.

**clockblock**
- \+ Budgets across devices need an authority; a folder can't refuse a
  loosened rule or split a budget.
- \+ Deletions, limits and categories are the same everywhere.
- − A server to run, and whoever runs it can read the history.

### Is there a better way?
Not for rules and budgets. For history alone, a folder with **encrypted**
files would keep the server from reading it, but the web page and views for
others would need the keys; ADR 0043 weighed that. "One writer per log" is
already how our history works.

**Recommendation:** keep ours. Nothing to take over.

## 5. Timeline and Screen Time

### How ActivityWatch does it
- **Timeline**: a row per bucket, zoom from a minute to months, up to 31 days
  at once. Filters by device, watcher, length, away and category; merging by
  app; also as a list ([Timeline.vue][aw-timeline]).
- Events can be edited and deleted one by one
  ([VisTimeline.vue][aw-vistimeline]).
- **Totals** are queries over the events: top apps, titles, sites,
  categories, for a day up to all time. Its source notes long ones are slow:
  6 to 8 s for a year of away history, so it splits them.
- **Several devices**: put in an order, and time at once goes to the first
  ([queries.ts][aw-multi]). The second device's apps lose that time.

### How clockblock does it today
- **Timeline**: one day, one device or all. Blocks of the same app or site,
  breaks up to 2 minutes included, with their titles; visits under a minute
  are summed up instead ([timeline.rs](../core/src/engine/timeline.rs)).
- Deleting by day, period, app or site. No editing.
- **Screen Time** is worked out from the same stretches. The total counts
  time on two devices once, while each app, site and category keeps its own
  full time.

### Pros and cons

**ActivityWatch**
- \+ Filters, zoom and long spans: good for looking for something.
- \+ Wrong entries can be corrected.
- − Raw events: hundreds of tiny bars a day.
- − With several devices, the order decides which app gets the time.

**clockblock**
- \+ Readable at once, and the total is right for several devices.
- − No filter or search: "when was I last on this?" means paging by day.
- − Apps can add up to more than the total. True, but needs a word in the UI.

### Is there a better way?
- **Filter by app, site or category**, over any period, as a list of days. It
  answers what AW's zoom is used for, without a second kind of view.
- **Search in titles** the same way, on the device only.
- **Editing: no.** A stretch is known by its start, and only its end moves
  (ADR 0043). Deleting covers mistakes.

**Recommendation:** keep ours, add the filter, then the search. The owner also
wants larger views; see the decisions.

### Only what is in front, or everything that is open?
Asked by the owner on 2026-12-27. Both programs record **only what is in
front**: the app in front, and the active tab of the browser in front.
clockblock also keeps tabs that play sound, with a mark for it.

Recording everything open, with a mark for what is on top:

| | Possible? |
|---|---|
| Mac: apps with a visible window | Yes, without a new permission; titles need Accessibility |
| Mac: apps that run without a window | Yes, but most run all day |
| Browser: all open tabs | Yes |
| Android | Hardly: one app is on screen, two in split screen, and the system doesn't tell normal apps what else is open |

**Kept by the owner as a deferred idea**, desktop only and never counted as use
([open questions](open-questions.md)).

**Recommendation: not now.** Open isn't used: the rows would grow with every open
tab and window, and the record of all tabs is much more private. What is seen
without being on top is mostly picture-in-picture, which is decided below,
and two windows side by side, where input shows which one is used.

## Decisions for the owner

1. **Sound without input: decided 2026-12-27**, for Screen Time and budgets
   alike (points 3 and 4 above):
   - the active tab of the browser in front plays sound: someone is there, the
     time goes on, and the whole device is *not away*;
   - sound from a background tab, or from a browser that isn't in front, is
     ignored;
   - locked or screen off is away, whatever plays;
   - a silent or muted video doesn't show that someone is there.

   This replaces what `activeTargets()` in
   [background.js:157](../clients/browser/background.js) does today.
   Two exceptions, see below: picture-in-picture, and a video in a visible
   window.
2. **Locked and screen off: decided 2026-12-27.** The stretch ends, and the
   timeline says "Away" with the reason: locked, screen off or no input.
3. **Threshold: decided 2026-12-27.** Record from 1 minute without input, and
   count 3 minutes or more as away when reading.
4. **Budgets and the last 3 minutes: decided 2026-12-27.** Held as not yet
   sure, dropped if the person turns out to be away. A step of its own after
   step 5.
5. **Titles: decided 2026-12-27.** Both, and configurable. Proposed settings,
   next to the other timeline settings:
   - how often a changing title may start a new row: every change, or at most
     every 10 s, 1 min (default) or 5 min;
   - apps and sites recorded without title and address: a list, empty at
     first.
6. **"No category" in Screen Time: decided 2026-12-27.** Built the same day.
7. **Timeline: decided 2026-12-27.** Add the filter by app, site or category,
   then the search in titles, and polish the view, with larger views as an
   option. Proposed for those:
   - **Day**, as today, with zoom into a few hours;
   - **Week**: one row per day on the same hours, so habits show;
   - **Month**: a calendar, each day shaded by its time; a click opens the day;
   - the filter and the choice of device apply to all three.
8. **Title labels: decided 2026-12-27.** Not now.

### Picture-in-picture

**Decided 2026-12-27:** a picture-in-picture video with sound counts as someone
being there. The rule above would miss it, since it usually plays from a
background tab or behind another app.

**Tested on macOS** with Zen 1.25b (Firefox 161), in an empty profile, with a
local video, its tab active and in the background:

| Signal | Browser's own picture-in-picture command | Started by the page |
|---|---|---|
| Floating window of the browser: window layer 3, where its normal window has 0 | **seen** | **seen** |
| `document.pictureInPictureElement` in the page ([webidl][ff-pip-webidl]) | not set | set |
| The tab's sound flag, video tab in the background | set | not tested |

- The Mac helper can read window layers with `CGWindowListCopyWindowInfo`. It
  needs no permission, and unlike the window's title ([title][ff-pip-title])
  the layer isn't translated.
- `document.pictureInPictureElement` alone isn't enough: it misses the
  browser's own command.
- `isCloningElementVisually` is reserved for the browser itself
  ([webidl][ff-pip-video]).

Also decided 2026-12-27: its site's time and budget run while another app is
in use, not only without input.

**Proposed rule** (the details are not decided):

- The helper reports "this browser has a floating window", the extension which
  tabs play sound, and the core combines them.
- Floating window, and exactly one tab playing sound, background or not: that site
  counts, as decided above, and the device is *not away*.
- Several tabs playing sound: nothing says which one floats. The
  device is *not away*, but no site gets the time.
- Locked or screen off: away, as always.

**Limits:** a paused floating video plus music in one other tab would count the
music. Not tested: pausing or muting, streaming sites, a full-screen app in
front, other browsers, Linux and Android.

### A video in a visible window

**Decided 2026-12-27:** a video with sound counts like a floating one when its
window can be seen, beside another app or on a second screen. The rule above
would stop counting it at the first click in the other app, and a second
screen would get around a budget.

**Tested on macOS**, with four windows of a test program: the part of each
that others don't cover, worked out from the positions and order that
`CGWindowListCopyWindowInfo` gives. Half covered, hidden and free windows came
out as 50, 0 and 100 %, and a closed one isn't listed. No permission needed,
0.4 ms a look.

**Proposed rule** (the details are not decided):

- The active tab of a browser window counts if it plays sound and at least
  half of the window can be seen.
- With several browser windows, the helper's and the extension's are matched
  by position and size, which both know.
- Locked or screen off: away, as always.

**Limits:** music in a visible tab counts too, as nothing tells it from a
video. Not tested: a real browser and video, two screens, matching several
windows, Linux.

## Sources

All at the commit read on 2026-12-26.

| Repository | Commit |
|---|---|
| aw-watcher-afk | `0aff703` (v0.14.5 has `19d6ba4`, same `afk.py`) |
| aw-watcher-window | `5f78135` (v0.14.5 has `9db0e0a`) |
| aw-watcher-web | `21d9122` |
| aw-server-rust | `81962a0` |
| aw-webui | `eaddc01` |
| aw-client | `b316db4` |
| aw-android | `342c0b2` |
| docs | `79a0f24` |

AW's code is MPL-2.0 per file. Nothing was copied here.

[ff-pip-webidl]: https://github.com/mozilla-firefox/firefox/blob/75dd3802a34c6708624dc36b508ed5899d22d790/dom/webidl/DocumentOrShadowRoot.webidl#L39-L40
[ff-pip-video]: https://github.com/mozilla-firefox/firefox/blob/75dd3802a34c6708624dc36b508ed5899d22d790/dom/webidl/HTMLVideoElement.webidl#L86-L88
[ff-pip-title]: https://github.com/mozilla-firefox/firefox/blob/75dd3802a34c6708624dc36b508ed5899d22d790/toolkit/locales/en-US/toolkit/pictureinpicture/pictureinpicture.ftl#L5
[aw-afk]: https://github.com/ActivityWatch/aw-watcher-afk/blob/0aff7036099cc777dcff6dade3d70221b82df024/aw_watcher_afk/afk.py#L77-L182
[aw-afk-config]: https://github.com/ActivityWatch/aw-watcher-afk/blob/0aff7036099cc777dcff6dade3d70221b82df024/aw_watcher_afk/config.py#L6-L14
[aw-afk-mac]: https://github.com/ActivityWatch/aw-watcher-afk/blob/0aff7036099cc777dcff6dade3d70221b82df024/aw_watcher_afk/macos.py#L135-L168
[aw-mac]: https://github.com/ActivityWatch/aw-watcher-window/blob/5f781359fa888f0e5164fed658be530cff5c94dc/aw_watcher_window/macos.swift#L1004-L1123
[aw-mac-state]: https://github.com/ActivityWatch/aw-watcher-window/blob/5f781359fa888f0e5164fed658be530cff5c94dc/aw_watcher_window/macos_state.swift#L107-L132
[aw-188]: https://github.com/ActivityWatch/aw-watcher-window/pull/188
[aw-85]: https://github.com/ActivityWatch/aw-watcher-window/issues/85
[aw-web]: https://github.com/ActivityWatch/aw-watcher-web/blob/21d91228dae5587194ce7802d06bca807b205d5b/src/background/heartbeat.ts#L70-L341
[aw-web-config]: https://github.com/ActivityWatch/aw-watcher-web/blob/21d91228dae5587194ce7802d06bca807b205d5b/src/config.ts
[aw-heartbeat]: https://github.com/ActivityWatch/aw-server-rust/blob/81962a0e412cfb7acf1c8a44bbad227d7b672950/aw-transform/src/heartbeat.rs#L12-L67
[aw-flood]: https://github.com/ActivityWatch/aw-server-rust/blob/81962a0e412cfb7acf1c8a44bbad227d7b672950/aw-transform/src/flood.rs#L7-L146
[aw-flood-default]: https://github.com/ActivityWatch/aw-server-rust/blob/81962a0e412cfb7acf1c8a44bbad227d7b672950/aw-query/src/functions.rs#L281-L294
[aw-schema]: https://github.com/ActivityWatch/aw-server-rust/blob/81962a0e412cfb7acf1c8a44bbad227d7b672950/aw-datastore/src/datastore.rs#L145-L252
[aw-queries]: https://github.com/ActivityWatch/aw-webui/blob/eaddc011af9f1e67175876d2b1d15a07d54fcb59/src/queries.ts#L239-L334
[aw-android-parser]: https://github.com/ActivityWatch/aw-android/blob/342c0b2d16ea700b701f76d5ab2160f8cca95aa3/mobile/src/main/java/net/activitywatch/android/parser/SessionParser.kt#L316-L420
[aw-android-alarm]: https://github.com/ActivityWatch/aw-android/blob/342c0b2d16ea700b701f76d5ab2160f8cca95aa3/mobile/src/main/java/net/activitywatch/android/watcher/UsageStatsWatcher.kt#L140-L154
[aw-android-screen]: https://github.com/ActivityWatch/aw-android/blob/342c0b2d16ea700b701f76d5ab2160f8cca95aa3/mobile/src/main/java/net/activitywatch/android/watcher/ScreenStateWatcher.kt#L23-L64
[aw-classify]: https://github.com/ActivityWatch/aw-server-rust/blob/81962a0e412cfb7acf1c8a44bbad227d7b672950/aw-transform/src/classify.rs#L268-L404
[aw-classes]: https://github.com/ActivityWatch/aw-webui/blob/eaddc011af9f1e67175876d2b1d15a07d54fcb59/src/util/classes.ts#L103-L190
[aw-sync-readme]: https://github.com/ActivityWatch/aw-server-rust/blob/81962a0e412cfb7acf1c8a44bbad227d7b672950/aw-sync/README.md
[aw-timeline]: https://github.com/ActivityWatch/aw-webui/blob/eaddc011af9f1e67175876d2b1d15a07d54fcb59/src/views/Timeline.vue#L15-L193
[aw-vistimeline]: https://github.com/ActivityWatch/aw-webui/blob/eaddc011af9f1e67175876d2b1d15a07d54fcb59/src/visualizations/VisTimeline.vue#L393-L437
[aw-multi]: https://github.com/ActivityWatch/aw-webui/blob/eaddc011af9f1e67175876d2b1d15a07d54fcb59/src/queries.ts#L449-L536
[aw-model]: https://github.com/ActivityWatch/docs/blob/79a0f24f63fb006b3cc0c23066d15737c610e3ee/src/buckets-and-events.rst
[aw-filtering]: https://github.com/ActivityWatch/docs/blob/79a0f24f63fb006b3cc0c23066d15737c610e3ee/src/features/filtering-data.rst
