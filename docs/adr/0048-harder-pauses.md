# 0048 — Harder pauses, and the camera

- Status: Accepted (2026-12-29, owner: "let's build all of this", about [android-blockers.md](../android-blockers.md); the two camera switches are theirs)
- Date: 2026-12-29
- Built: a sentence on Android, the Mac and in the browser; codes and the camera on Android
- Related: [0012](0012-emergency-bypass.md), [0031](0031-android-mechanism.md), [rules.md](../rules.md), [security-privacy.md](../security-privacy.md)

## Context
A pause was a countdown. It is easy to wait out with the thumb ready, and each
app remembered by itself that it was over: on Android one pause opened an app
for the whole of a schedule, on the Mac until anything else changed. Nudge and
Curbox let the user choose something that takes more than waiting.

## Decision

### What a pause can ask for
In a rule, `level: { friction: … }`, also as a step of a budget:

| `kind` | Asks |
|---|---|
| `delay`, `ms` | to wait |
| `type_phrase`, `text?` | to type a sentence: the user's own, or "I want to spend my time on this now." |
| `scan`, `code`, `label?` | to scan a code somewhere else: any QR code or barcode, such as the shampoo's |
| `confirm` | only to press Continue |

- **Order**: scan > wait > sentence > confirm. A longer wait or sentence is
  stricter. The strictest one that applies is asked for, not all of them.
- Changing the code is a `loosen`: the new one may be within reach. So is a
  shorter sentence; another one as long isn't.
- A sentence counts as typed whatever the capitals, spaces, kind of quotes and
  final full stop. Pasting it doesn't work.
- **The code itself isn't kept**, only a salted hash. The rules file, which can
  be read and shared, then can't be used to print it. The number under a
  barcode still can be typed into a code maker: this is a pause, not a lock.
- UPC barcodes read as EAN-13 with a leading 0, as Apple's reader has them.
- **Where nothing can be scanned, 3 minutes of waiting take its place**: in a
  browser, on a computer, without a camera, or with "Can't scan it?". Nobody
  is locked out by a lost bottle, and it is longer than the default wait.
- The emergency bypass (0012) stays where it was, for blocks.

### Getting past it
- **The core decides** ("the UI never decides"): an app hands in what was typed
  or scanned to `pause.pass` and hears whether it was right. That someone
  waited, or can't scan, is the app's word.
- A pass holds for **15 minutes**, then the same pause asks again. The setting
  is `pause.lasts`, 1 min to 24 h; longer is a `loosen`.
- It is for the app or site that was paused and what is below it, and for the
  rules behind the pause: another rule on a part of it still asks. A stricter
  level ends it.
- It stays on the device, in memory: after a restart the pause asks again.

### The camera
- **Two switches on each device** (*owner*), both off: see yourself while you
  wait, and on block screens. They aren't part of the rules: the wait is the
  same without them, so turning them off isn't a `loosen`.
- A live picture and nothing else: not recorded, stored, analysed or sent. It
  runs while that screen is in front.
- The permission is asked for when a switch is turned on or a code is scanned.
  Without it, without a camera, or while a call uses it: the plain screen.
- Libraries: CameraX and ZXing, both Apache-2.0, neither needs Google Play
  services.
- No photo when a bypass ends, for now.

## Alternatives considered
- Passes kept by each app, as before: three versions of one rule.
- A length for each pause instead of a setting: one more question in every
  rule. Can still come.
- ML Kit for codes: better at bad pictures, but closed and tied to Google.
- Keeping the code in the rule as it is: simpler, and printed again in a
  minute.
- Several tasks in one pause ("wait, then type"): possible later as a list.

## Consequences
- Existing pauses now ask again after 15 minutes.
- Older versions can't read a rule with `scan`, nor settings with another
  `pause.lasts` than the default, and say so (0039).
- Scanning and the camera on the Mac come with the iOS client: both use the
  same Apple API.
- Later kinds: maths, holding a button, NFC tags, asking a friend (with
  circles).
