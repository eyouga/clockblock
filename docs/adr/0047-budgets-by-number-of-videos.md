# 0047 — Budgets by number of videos

- Status: Accepted (2026-12-29, owner: "let's build all of this", about [android-blockers.md](../android-blockers.md))
- Date: 2026-12-29
- Built: the rule, YouTube Shorts on Android, videos in the browser
- Related: [0042](0042-combined-budgets.md), [0045](0045-parts-of-android-apps.md), [0046](0046-earned-time-progress-api.md), [budgets.md](../budgets.md), [rules.md](../rules.md)

## Context
Short videos have no natural end, and minutes are a poor measure of them: the
block falls in the middle of one. "Ten a day", or "this one a friend sent me,
but not the next", ends between two. Curbox and Nudge have limits by number.

## Decision

### The rule
- **A budget with another unit**, not a new type: `limit: 10 videos`. Targets,
  windows, `combined`, warnings and approval stay as they are.
- `limit` is a text, `30m` or `10 videos`. A plain number stays seconds. An
  older clockblock refuses the text rather than reading 10 as 10 seconds.
- **`window: visit`**, for videos only: starts over each time the targets are
  opened. `limit: 1 video` with it is "just this one".
- **The last video may be watched to its end.** A step at p % of n videos
  applies when the next video after ⌈n·p/100⌉ opens; the block at 100 %
  applies when video n + 1 opens. The presets keep their names; there is no
  pause between two videos, so `default` and `strict` do the same. `plus` is a
  time, and refused here.
- Limits in different units aren't comparable: changing the unit counts as a
  `loosen`, and waits.
- Earning rules (0046) raise budgets of time only.

### Counting
- A source says **which video is in front as a text of its own**
  (`video` in `activity.report`). A text not seen before in this window counts
  one. Going back to an earlier video is free, and so is watching it again.
- The text never says which video it was. It is used for counting only: not
  stored, not in the timeline, not sent to the server. After a restart the
  video in front may count once more.
- A budget counts **at most one more than its limit**, the one it blocked.
  Trying again and again doesn't use up a later raise of the limit.
- It is stored and synced as a budget's counter (0042), a millisecond for each
  video, as results are (0046). Two devices add up.
- **Each unit has its own counter.** The id is the rule's lineage for time, and
  a UUID v5 of lineage and unit for anything else. Otherwise a budget changed
  from 30 min to videos would start at 1,800,000 of them. The same holds for
  earning rules changed from time to cards.
- A **visit** ends when its targets were out of sight for 2 s; 5 min once it
  went over, or the block itself would end it. Visits stay on the device, in
  memory.

### Telling videos apart
- **Browser**: by the address, on YouTube, Instagram, TikTok and Facebook. The
  extension numbers the ones it sees and passes on the number.
- **Android**: by how far the list of videos was scrolled, in the "parts of
  apps" service (0045). Tested in the emulator with YouTube:
  - Scroll events carry distances. A swipe that is let go adds up to nothing,
    one that moves on to the height of a page. No text is read.
  - Which list it is comes from the view's identity in the window. Coming back
    to YouTube shows the same list, a link to another Short opens a new one.
  - A list counts after a second in front: opened by a link, YouTube first
    shows what it had open before.
- An ad between two Shorts counts as a video: telling it apart would take
  reading the screen.
- Android 8 has no scroll distances: there only opening counts.

## Alternatives considered
- `limit_count` as a type of its own: a second copy of everything a budget
  has. Numbers of *opens* could become another unit later.
- `limit: 10, unit: videos`: older versions would read it as 10 seconds.
- Reading the video's title or author on Android to tell videos apart, as
  Curbox does: sees more than it needs, and breaks on two videos by the same
  author.
- Counting a video only after some seconds: flicking through would be free.
  Swipes count at once.

## Consequences
- The server needs this version before a device sends such a rule, and older
  devices name it as unreadable (0039).
- Reels in the Instagram app follow once their views are known (0045); the
  core and the rules need no change.
- iOS: Apple's Screen Time API measures time, not videos. To be looked at with
  the iOS client.
