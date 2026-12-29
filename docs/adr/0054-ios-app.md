# 0054 — iOS: Screen Time frameworks, and a plan instead of a loop

- Status: Proposed (iOS is paused, see [roadmap.md](../roadmap.md#next-owner-2026-12-29))
- Date: 2026-12-29
- Related: [ios.md](../ios.md) (what Apple allows, with sources, and the
  slices), [0013](0013-shared-rust-core.md), [0014](0014-declarative-enforcement-capabilities.md),
  [0020](0020-platform-scope.md), [0033](0033-android-app.md),
  [0042](0042-combined-budgets.md)

## Context
The owner wants clockblock on iOS next. On the Mac and on Android something of
ours runs all the time: it sees the app in front, and the core decides again
every second. iOS allows neither. An app may set up blocks, start and end times
and amounts of use ahead of time. iOS then applies them, and wakes a small
extension with about 6 MB of memory when one is reached.

Until iOS 26.4, apps were anonymous tokens and usage could not leave Apple's
extension. In the EU, a person can now let one app read bundle ids, sites and
hours. The docs so far assumed the old state.

Two things are not known, and only a real iPhone can tell: whether iOS wakes the
extension on time, and whether the core fits in it.

## Decision
- **Apple's Screen Time frameworks, with `individual` authorization**: Family
  Controls, Managed Settings, Device Activity. The user can end it in Settings
  at any time. The phone then reports it, and its strength is `UserKillable`.
- **The core hands out a plan.** Next to the desired state it says when something
  changes next, and for each budget which apps count and how much is left, other
  devices included. The Swift adapter sets that up with Apple's frameworks and
  decides nothing.
- **The core takes amounts as well as seconds**: "at least this much", and "this
  much in that hour". It doubts an amount larger than the time that went by.
- **The same core runs in the app and in the monitor extension**, on one database
  in their App Group. Each opens it, works, writes and closes, one at a time. The
  extensions that draw the shield only read texts prepared by the core.
- **Real usage where the user allows it, picked apps elsewhere.** Rules keep
  naming apps by id. What a token stands for stays on the phone, never in a rule
  and never in sync.
- **iOS 26.5 or later**, for the shield's button that opens clockblock. Pauses
  and the bypass depend on it.
- **No push at first.** The phone syncs when it is opened, when it is woken, and
  when iOS allows a refresh. Until it hears from the others, it goes by what it
  knows, as every device does offline ([0008](0008-configurable-offline-allowance.md)).
- **The prototype comes first** and settles the unknowns, with limits written down
  before ([ios.md](../ios.md#slice-0-a-prototype-that-answers-the-doubts)). If
  iOS can't be relied on to wake us, there is no iOS blocker.
- **In Safari, the browser extension**, with its shared logic and a background
  script of its own. It is the only way to tell sections, videos and titles on
  iOS.

## Alternatives considered
- **A second, small engine in Swift** for the extension: two places that decide,
  which must agree. The core seems to fit. If it doesn't, the extension gets a
  prepared list, still made by the core.
- **Only the tokens picked by hand**, the same everywhere: simpler, and without
  Apple's prompt. But no Screen Time page, and each category picked again on each
  phone. It stays as the way outside the EU.
- **A VPN or a content filter**: sees sites, not apps. Content filters need a
  supervised or a child's device, and VPN apps an organization. The URL filter of
  iOS 26 needs neither, but a lookup server; it may be added later for sites.
- **Managing the phone (MDM, supervision)**: strong, but
  [meant for phones an organization owns](https://support.apple.com/guide/deployment/about-device-supervision-dep1d89f0bff/web),
  and clockblock's server would have to manage them.
- **Shortcuts that run when an app opens**: no paid account, but set up by hand
  for each app, and nothing is counted or blocked.
- **Following the others' budgets by push only**: needs a relay with Apple's key
  before the first use, and silent pushes aren't guaranteed.

## Consequences
- Needs the paid developer program, even for one's own phone, and Apple's
  approval for each extension before others can install it.
- Budgets are exact to about a minute at best, not a second. Across devices a phone can
  block late, by the time since it last heard from them.
- In the timeline, an iPhone's apps have the right length per hour, but not the
  right place in it ([0043](0043-history.md)).
- Parts of apps and budgets by number of videos don't work in iOS apps. Such
  rules show as not enforceable on this device.
- The plan also describes what the other clients find out by ticking. They stay
  as they are, and tests can compare the two.
- Pauses got past and test blocks move from memory to the database, on every
  platform.
- Nobody else's GPL code in `core/`, `model/` or the iOS app
  ([0045](0045-parts-of-android-apps.md), [Q1](../open-questions.md)).
- Apple can change or break it with any version. The prototype stays as a test
  page behind dev mode.
