# 0049 — Hiding parts that share a screen, such as a feed

- Status: Accepted (2026-12-29, owner: "let's build all of this", about [android-blockers.md](../android-blockers.md))
- Date: 2026-12-29
- Built: YouTube's home feed, and the button of a blocked part; tried in the emulator with YouTube 20.10.41
- Extends: [0045](0045-parts-of-android-apps.md) (its step 5)
- Related: [0048](0048-harder-pauses.md), [platforms.md](../platforms.md), [security-privacy.md](../security-privacy.md)

## Context
A blocked part of an app is left with Back (0045). That is right for a page
of its own, like Shorts. YouTube's home feed is the page the app starts on:
Back would leave the app, and search and subscriptions are reached from there.
0045 planned a plain cover for such parts.

## Decision

### No new kind of rule
- The feed is a part like any other: `com.google.android.youtube/home`. Rules
  block it, ask for a pause before it, or give it a budget. **How a block
  looks belongs to the part**, in the app's table (`Parts.kt`): left, or
  covered. So the core, sync and other devices need nothing new.
- A template "YouTube home feed" offers it.

### What it looks like
- **Blocked**: a plain surface over the feed, "Home feed is blocked now". A
  tap shows the reasons and the bypass, with a way back to the app.
- **A pause**: the same surface; a tap starts the pause. Nobody waits who only
  came to search.
- What floats over the feed stays free: YouTube's small player is cut out.
- **The button that leads to a blocked part is hidden too**, as Nudge does for
  Reels. A switch on each device, on by default. Only for a block, and only
  for parts that are left with Back: "Home" also leads to the search.
- A covered feed isn't being used: its time counts for the app, not for the
  feed.

### Recognising it
- By names and sizes of views, as before, and by **which tab is chosen**. Its
  list has the same name on every page; only the home page has the logo above
  it while the first tab is chosen. The logo scrolls away, so a list once
  recognised stays so.
- Such a part is only looked for if a rule names it.
- **Which button leads to Shorts is learned**, not read from its label: it is
  the tab that becomes chosen as Shorts comes up. The chosen tab alone would
  be wrong, since Shorts opened from the search results leave "Home" chosen.
  So the button is hidden from the second time on.

### Drawing it
- Windows of the second accessibility service: no permission to draw over
  other apps. They lie over everything, also the notifications, so they go
  away as soon as another window is in front, and are looked at twice a second
  until the app is back.

## Alternatives considered
- A level "hide" in rules: one more word for every client to know, for what is
  a block to the user.
- One cover with a hole: a window takes all touches in its rectangle, so
  several are put around the hole.
- Reading the label of the button: simple, but 0045 promises never to read
  what is written.
- Hiding what is below a video (suggestions, comments): they are one list with
  the title and the description, and nothing in it has a name.

## Consequences
- The feed shows for up to about half a second before it is covered.
- Menus and dialogs of the app are windows of their own: while one is open the
  feed behind it isn't covered.
- Short messages at the bottom can be partly hidden by a covered button.
- Instagram's feed, Explore and stories need the look at a phone with an
  account (0045, step 1).
- Feeds of websites aren't hidden: the start page of a site has no path of its
  own to name. The extension could do it later.
