# What other Android blockers do, and what we take

From the feature lists and parts of the source of
[Nudge](https://github.com/astraedus/nudge),
[Curbox](https://github.com/curbox-app/curbox-android) and
[Scrolless](https://github.com/duartebarbosadev/Scrolless), read on GitHub on
2026-12-27. Nothing was run. The owner chose from the list the same day.
Each part gets its ADR, or a place in one; [Order](#order) says what is
built.

Budgets, limits and kinds of pause belong in the shared core, so the Mac has
them too. Only detecting and covering parts of a screen is Android code.

## What we take

| Feature | From | How it fits | Where |
|---|---|---|---|
| Block only short videos (Reels, Shorts, TikTok, Facebook, Snapchat) | all three | sections of apps | [ADR 0045](adr/0045-parts-of-android-apps.md) |
| Keep videos friends send | Curbox, Scrolless | an exclusion below Reels | ADR 0045 |
| Limit by number of videos, "just this one" | Curbox, Nudge | a budget in videos: built | [ADR 0047](adr/0047-budgets-by-number-of-videos.md) |
| Hide part of a screen: a feed, a tab, stories | Curbox, Nudge (Reels tab) | a blocked part that shares its screen is covered, the rest stays usable: built for YouTube's feed and buttons | [ADR 0049](adr/0049-hiding-parts-that-share-a-screen.md) |
| So much per hour, not per day | Scrolless | `window: hour`: built | [ADR 0051](adr/0051-budgets-per-hour.md) |
| Harder ways back in: hold, type a sentence, maths, QR code, NFC tag, ask a friend | Curbox, Nudge | kinds of `friction`: a sentence and codes are built. "Ask a friend" fits circles | [ADR 0048](adr/0048-harder-pauses.md) |
| See yourself while waiting | Nudge | [below](#the-camera): built | [ADR 0048](adr/0048-harder-pauses.md) |
| Other apps report progress | Curbox | [below](#other-apps-an-api), with earned time | |
| Live counter, reminders after long use, widgets, times walked away | Nudge, Curbox | settings of the phone; the core counts turning back: built | [ADR 0050](adr/0050-extras-of-the-phone.md) |
| Open a better app instead | Nudge | buttons on pauses and block screens: built | ADR 0050 |
| Black and white, held notifications, Do Not Disturb | Curbox, Nudge | a mode Android runs while a focus rule is on: built. Notifications aren't read | [ADR 0052](adr/0052-focus-quiet-and-gray.md) |

**On hold** (owner): the focus timelapse, photos of the desk or the screen
made into a short video. Pictures of the screen could hold private messages.

**Left out** (proposed): focus music. It is a lot of audio code for what a
music app does; starting the user's own playlist with focus gives most of it.

## Order
1. Reels and Shorts, then friends' videos: built for Shorts. Reels wait for a
   look at a phone with an account.
2. Budgets by number of videos, "just this one" included: built for Shorts
   ([ADR 0047](adr/0047-budgets-by-number-of-videos.md)).
3. Hiding feeds and tabs: built for YouTube
   ([ADR 0049](adr/0049-hiding-parts-that-share-a-screen.md)).
4. Harder ways back in: a sentence, codes and the camera are built
   ([ADR 0048](adr/0048-harder-pauses.md)).
5. Counter, widgets and the rest: counter, reminders, widget and apps to open
   instead are built ([ADR 0050](adr/0050-extras-of-the-phone.md)), and what
   the phone does during focus ([ADR 0052](adr/0052-focus-quiet-and-gray.md)).

Earned time and the API have their own steps
([ADR 0046](adr/0046-earned-time-progress-api.md)): built for time, and for Anki
cards on a computer.

## The camera
Built ([ADR 0048](adr/0048-harder-pauses.md)). The owner likes it. In Nudge,
"Mirror" shows the front camera during the wait before a blocked app opens; a
switch shows it behind every block screen; and a photo can be added when a
timed session ends. The first two record nothing.

Proposed:
- **A setting of each device, not of a rule**: "Show me the camera while I
  wait", and the same for block screens. The rule stays a pause of so many
  seconds. So nothing changes in rules or sync, a device without a camera
  shows the plain countdown, and turning it off isn't a `loosen`: the wait is
  the same.
- Off by default. The camera permission is asked for when it is turned on.
- **Only a live picture**: never recorded, saved, analysed or sent. The camera
  is open while that screen is in front and closes with it.
- The plain countdown takes over if the camera is refused, or busy in a call.
- The Mac could do the same; its camera light shows when it is on.

Decided by the owner (2026-12-29): **two switches**, one for the wait and one
for block screens, each on its own.

Proposed, still open: no photo when a bypass ends, for now. It is the one part
that stores pictures, and shared bypasses would raise who sees them.

## Other apps: an API
In Curbox, apps the user approved can start and stop focus, switch blocks on
or off, read usage, and offer **conditions for unlocking**: "finish 20 cards".
Curbox opens the other app's screen, which answers yes or no; it ships no
connection to Anki. Approval is tied to the app and its signature.

The conditions are what earned time lacks for counting results instead of
minutes. The design, with the owner's decisions of 2026-12-29, is in
[ADR 0046](adr/0046-earned-time-progress-api.md): other apps only report
progress, and the user decides what it is worth.

## License
Curbox asks that whatever uses, adapts or ports its code be **GPL-3.0 or
later**, so that is the license proposed for all of clockblock
([Q1](open-questions.md)). Nothing has been copied yet.
