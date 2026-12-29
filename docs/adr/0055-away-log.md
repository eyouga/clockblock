# 0055 — Time away: when it begins and ends, sound that can be seen, and budgets that wait until they are sure

- Status: Proposed
- Date: 2026-12-29
- Refines: [0043](0043-history.md) (step 5 and 5b, and what they left open), [0042](0042-combined-budgets.md) (when time goes into a counter)
- Amends: [0030](0030-macos-and-firefox-mechanisms.md) (what the helper and the extension report)
- Related: [comparison with ActivityWatch](../activitywatch-comparison.md#2-away-time)

## Context
[0043](0043-history.md#away-time-is-a-log-of-its-own) decided that time away is
recorded next to what was in front and subtracted when reading, that only sound
from something that can be seen shows that someone is there, and that budgets
drop the last minutes before someone left. It left open when time away begins
and ends, who writes it, what sleep does to it, how a video is matched to a
window, and how a budget holds time.

## Decision

### What was open
| | ActivityWatch | clockblock | Why |
|---|---|---|---|
| Who says it | One watcher for each computer | **One source for each device**: the Mac helper or the Android service, a browser only where there is neither | Two that each measure idle time disagree about one person |
| *No input* begins | At the last input | The same, but never before the last return, sound or start | An input from before a lock says nothing about after it |
| *Locked*, *screen off* begin | Locked, when it happens; the screen going off isn't known | When it happens. They end *no input*, and **the first reason stays**: off, then locked, then lit to type a password is one absence | It is one absence to the person |
| It ends | At the first input, or at the unlock | The same. With *locked* or *screen off* only once the device is unlocked and lit | Typing a password is not use |
| Asleep | Extended over the sleep only if waking wasn't an input | **An absence lasts until someone is back**, sleep included | Otherwise a night is a gap that says nothing |
| Asleep, but nobody was away before | A gap | A gap: the device's own clock stood still while the time of day went on | Nobody knows who closed the lid, or when |
| clockblock stopped, or heard nothing for 20 s | A gap | The absence ends at the last word | Nothing was observed |
| The screen goes off by itself after two minutes | Away from the last input | The same, though it is less than three minutes | Nobody was there. Whoever locks it touches something first |

A gap in both logs therefore means: off, not running clockblock, or asleep
without the screen going off first.

### The log
- **A third kind of stretch**, `away`, with a reason in place of an app or site,
  in the same table on devices and server. It is limited, shared and deleted by
  the same code. It is never a target: no rule or category can match it.
- Deleting an app, a site or titles leaves it; deleting a period takes it too.
- **Stretches that touch are one absence**: one that was cut after 12 hours, or
  *no input* that turned into *screen off*. An input leaves a gap, if only of a
  millisecond, so two short times without input are never added up. The rule
  is one function in `model/src/away.rs`, for devices and server.
- **Away from 3 minutes** when reading can be set for each device, from 1
  minute to an hour, and changes the past too. It is a setting of the view:
  **budgets always take 3 minutes**, or a view could loosen a rule.
- The timeline lists absences when one device is looked at. Of several, someone
  away from one is often at another.

### Sound that can be seen
- **The core decides**, from two halves that don't know each other: the browser
  says which tabs play, whether each is the one its window shows, and where that
  window is; the helper says where all windows are, from front to back, and
  which float above the others.
- A tab counts if it plays sound, isn't muted, is the one its window shows, and
  that window is in use or **at least half of it can be seen**. The two halves
  are matched by position and size, within 10 points.
- **A floating window of a browser** that can be seen as well shows that someone
  is there. If exactly one tab plays, it is that one's site; if several do, no
  site gets the time.
- What can be seen is a sign of someone, as an input is. Its site gets the time
  in the timeline, budgets and video counts, beside whatever is in front.
- **Asked for only while a tab plays.** The daemon's answer to a report names
  the apps whose windows it wants (`windows_of`). The helper then sends
  positions, and names only those apps. Titles are never read for it, the
  positions are not stored, and nothing of it reaches the server.

### Budgets
- **Time since the last sign of someone is held**: it counts for blocking at
  once, and is shown. It goes into the counter at the next sign. After three
  minutes without one it is dropped, and at once if the screen went off by
  itself.
- So a counter still only grows (0042), and the server and other devices hear
  of time only once it is sure. That is at most three minutes late.
- **Earning waits until it is sure**: it would give time and take it back.
- A source that can't say when the last input was, such as Android, counts at
  once, as before. A phone's screen goes off by itself soon enough.
- Stopping clockblock counts what is held: someone is mostly there to stop it.
  A crash loses it, three minutes at most.

### Exchange
- A device says that it knows time away (`away` in the request), and the server
  says that it takes it (`away` in its status).
- **A device that doesn't know it gets stretches with it cut out**, by the
  3 minutes. Of an absence that had only just begun, up to 3 minutes can stay.
- To an old server a device sends no time away; it goes there after the update.
  Until then other devices take time without input as use. As always, the server
  is updated first.
- **Time away that goes on is no reason for an exchange.** Otherwise a phone on
  the table would send every five minutes that it is still there.
- What a device fetched before its own update keeps that time cut out, without a
  reason: right in length, and not worth sending years of history again. So
  devices are best updated close together.

## Alternatives considered
- A table of its own for time away: a second path for limits, deletions, the
  exchange and its order, to say the same things.
- *Not away* as a log, as in ActivityWatch: without it there is no time at all,
  so everything recorded so far would vanish.
- The helper decides what can be seen: the geometry would be written once for
  each system, out of reach of the tests.
- Asking the page whether it floats: misses the browser's own command
  ([tested](../activitywatch-comparison.md#picture-in-picture)).
- Taking time out of the counter again when someone turns out to have left:
  counters are merged by the larger value, so it would come back.
- One setting for budgets and views: whoever wants a looser budget should change
  the rule, which waits a day.

## Consequences
- Reading for more than 3 minutes without touching anything is away, as in
  ActivityWatch. The setting helps for views, not for budgets.
- A silent or muted video is away. Music in a visible tab counts: nothing tells
  it from a video.
- A deletion that cuts through *no input* can leave parts under three minutes,
  which then count as use.
- A window that is transparent to the eye but not to the system covers what is
  below it.
- A phone writes one more stretch each time its screen goes off.
- Tested: the rules, with a made-up Mac and browser (`core/src/engine/presence/tests.rs`),
  and three devices that leave, delete and exchange at random
  (`server/src/history/device_tests.rs`). **Not yet tested**: a real video in a
  visible window, a floating one while another app is in use, and two screens.
- Gaps from before stay without a reason. The time away in an ActivityWatch
  database can become away stretches now, once and by hand.
