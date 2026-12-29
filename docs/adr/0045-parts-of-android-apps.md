# 0045 — Parts of Android apps: Reels, Shorts, videos from friends

- Status: Accepted (the license part stays a proposal, Q1)
- Date: 2026-12-27; accepted 2026-12-29 (owner: "let's build all of this")
- Built: YouTube Shorts, and hiding the home feed ([0049](0049-hiding-parts-that-share-a-screen.md)), tried in the emulator with YouTube 20.10.41. Instagram Reels waits for a look at the owner's phone (step 1): the emulator has no account
- Amends: [0031](0031-android-mechanism.md) (never reads screen content), [0035](0035-category-includes-templates-site-sections.md) (sections of apps were left open)
- Related: [0028](0028-local-first-standalone-mode.md), [0043](0043-history.md), [0044](0044-alpha-releases.md), [rules.md](../rules.md), [android-blockers.md](../android-blockers.md), [open-questions.md](../open-questions.md) Q1

## Context
On the web a rule can cover part of a site (`instagram.com/direct`). On
Android an app counts as a whole: limiting Reels also limits messages. The
owner wants each part of an app to have its own rules: block Reels and keep
messages, watch what a friend sent, watch one and not the next forty.

0031 rules this out: our accessibility service has
`canRetrieveWindowContent = false` and only learns which app is in front.

### How others do it
Read on GitHub on 2026-12-27, not run. All three are GPL-3.0, in Kotlin, and
use an accessibility service that reads the tree of views.

| | [Nudge](https://github.com/astraedus/nudge) `21688dfd78` | [Curbox](https://github.com/curbox-app/curbox-android) `aadf3ee09e` | [Scrolless](https://github.com/duartebarbosadev/Scrolless) `05d9df7e46` |
|---|---|---|---|
| Reels, Shorts | ids of the full-screen player, visible and filling the window | a small script per app | ids, or the shape of the layout where an app has none |
| Reel from a friend | counts as Reels | noticed by its reply bar | can be allowed: sender, time and reply bar shown, and no "suggested" title |
| One reel or the next | counts them | author and caption text | not looked at |
| Reads text | rarely, as a fallback | yes | some labels |

- **The player is the reliable sign, the tab is not.** Nudge's
  [issue 18](https://github.com/astraedus/nudge/issues/18): in some 800 tries
  no Instagram tab ever said it was selected, so its home feed and Explore
  detection was probably dead.
- Views next to the visible one stay in the tree. A match must be on screen
  and of the right size.
- Ids change with app updates, and differ between the normal and Lite apps.

## Decision

### Sections of apps, named like sections of sites
- An app target may carry a section: `com.instagram.android/reels`. As with
  sites (0035), it covers what is below, the most specific entry wins, and an
  app without a section covers all of them. Budgets on Instagram keep
  counting its Reels.
- A reel sent by a friend is **below** Reels:
  `com.instagram.android/reels/from-friends`. "Reels, except from friends" is
  a category with an `excludes`, which exists already: no new kind of rule.
- A client that predates this never matches such an entry, so the rule on the
  whole app applies to it.
- Section names are ours, a fixed list per app, not free text. Templates
  offer them: "Instagram Reels", "Short videos" (Reels, Shorts, TikTok…) with
  the web paths included.
- Timeline and Screen Time show the section, under its app.

### A second accessibility service, off by default
Android fixes at build time whether a service may read screens. So the reading
is a service **of its own**, "Clockblock: parts of apps", which the user turns
on in Android's settings:
- The existing service stays as it is, blind to content. Who doesn't want
  sections gives nothing more than today.
- The new one looks only while an app is in front that a rule or category
  names a section of. Android passes it events from those apps only
  (`packageNames`, set while it runs; our own app when there are none). That
  it doesn't ask for the screen of others is our code's promise.
- It reads **ids, sizes and visibility** of views. It never reads what is
  written in them, unless the step "one at a time" proves impossible without;
  then in memory only, as a hash, and this ADR is amended first.
- Nothing it sees is stored, logged or sent. Only the section's name leaves
  it. Debug builds may log ids, never text.

### Detecting
- One table per app: section → ids and conditions (visible, share of the
  window, others required or forbidden). Data with tests on recorded trees,
  not code spread over the service. It ships with the app and isn't
  downloaded.
- Looked at when the window or its content changes, a few times a second at
  most, off the main thread.
- First: Instagram Reels and YouTube Shorts. Home feeds and Explore aren't
  promised: Nudge fails on them, but Curbox has scripts that cover Instagram's
  feed and Explore and leave messages. The look at the phone (step 1) tells.

### Blocking
- A blocked section is left with **Back**, and a short notice says so. If the
  section is still in front after 1.5 s, or again within 10 s, the block screen
  covers it too, with explanation and bypass as for an app. Back comes first
  even then: YouTube puts a covered video in a floating window, where it plays
  on.
- Rules on a whole app had the same gap. So before covering an app that is
  playing something and can float, clockblock presses pause, then Back. Pause
  may also reach music playing from another app.
- The rest of the app stays usable.
- **Hiding** (step 5) is a second action, for parts that share a screen with
  the rest, such as a feed or a tab: a plain cover over that part, moved with
  it, instead of Back. Needs the position of views, which is read anyway.

### When an update breaks detection
- "Not in Reels" and "Reels not recognised any more" look the same. So each
  table also has **landmarks**, ids seen in ordinary use of the app. When an
  app has a new version and none of them shows up in a minute of use, its
  sections are marked *not working*, and the user is told.
- Rules on the whole app go on. For rules on its sections the user chooses:
  **say so and let it through** (default, since blocking all of Instagram for
  a Reels rule would take the messages too), or treat the whole app as the
  section until an update.

### One at a time
"This one, but not the next": a rule on a section with a number of items per
visit, 1 for "just the one I opened". The next item is what is blocked.
Whether scroll events are enough to tell a swipe to the next video from an
aborted one is to be tested; Curbox needs the author's name for it. The shape
of the rule is decided with that test, together with `limit_count`
([open-questions.md](../open-questions.md#deferred-ideas)).

*Tested and built 2026-12-29, with [0047](0047-budgets-by-number-of-videos.md):
scroll distances are enough, and no name is read.*

### License
- **GPL-3.0 or later for the project** is proposed; the owner leans to GPL
  (2026-12-27), and Curbox asks "or later" of whatever uses its code. Q1 has
  what is left to settle. It lets us take code from the three above.
- Borrowed code stays in `clients/android/`, each file with its origin,
  copyright and license, and the app's About page lists them. **None in
  `core/` or `model/`**: they are to run on iOS too, and a GPL app in Apple's
  store needs the consent of everyone who wrote part of it.
- The license file must be in the repository **before** an APK with borrowed
  code is released (0044).
- Our own table and detector, borrowing where it helps, rather than one
  project's service: theirs are tied to their own rules and timers.

### Steps
1. **A look at the phone**: a debug build that logs ids on Reels, a friend's
   reel, the home feed, messages and Shorts. It decides whether the rest is
   worth building, and what the table says.
2. Reels and Shorts as sections: target, service, detection, Back, templates,
   the timeline.
3. Reels from friends.
4. One at a time.
5. Hiding feeds and tabs.
6. Other apps (TikTok, Facebook, Snapchat, Lite versions), as asked for.

## Alternatives considered
- Turning on `canRetrieveWindowContent` in the existing service: one switch
  less, but every user would give it, also those who only block whole apps.
- Patched apps without Reels (ReVanced and the like): works best where it
  works, but the user has to install a changed app, and it can't follow a
  budget.
- Blocking the web addresses of Reels by a local VPN: the app loads messages
  and Reels from the same servers, encrypted.
- Recognising the video from screenshots: slow, costly, and sees everything.
- Only the web versions, where sections work today: loses notifications and
  the camera. Good advice until this is built.

## Consequences
- A tighter grip on the phone's screen than any part of clockblock had.
  security-privacy.md must describe it when step 2 lands.
- Upkeep for each app, for as long as it is supported.
- Google Play would want a justification for the service; clockblock isn't
  distributed there (0031).
- Two services can be on or off independently: health must show each.
- iOS can't do this (0035).
