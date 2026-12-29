# iOS: what Apple allows, and the plan

**Paused** (owner, 2026-12-29): the web UI, Linux, and polish on Android and the
Mac come first ([roadmap.md](roadmap.md#next-owner-2026-12-29)). Before starting,
check the versions and Apple's pages again.

Written on 2026-12-29, before any code. The decision that follows from it is
[ADR 0054](adr/0054-ios-app.md) (proposed). Newest versions that day: iOS
27.3.1 and Xcode 27.3 ([releases](https://developer.apple.com/news/releases/)).

**Where a fact comes from.** A link to `developer.apple.com` is Apple's own
documentation, read that day; the iOS version is the one Apple gives there.
*(others)* means other developers say so, in their source or on Apple's forums,
of which only search extracts could be read. *(to test)* means nobody says.
Nothing was run on an iPhone.

1. [In short](#1-in-short)
2. [What Apple allows](#2-what-apple-allows)
3. [Feature by feature](#3-feature-by-feature)
4. [How it would work](#4-how-it-would-work)
5. [Plan](#5-plan)
6. [Other iOS blockers](#6-other-ios-blockers)
7. [What the owner decides or does](#7-what-the-owner-decides-or-does)

## 1. In short

- **It is possible.** Budgets, schedules, focus, pauses and the bypass all work
  on iOS, also with clockblock closed, through Apple's Screen Time frameworks.
  There is no other route to an adult's apps.
- **In the EU an app may now read real usage** (iOS 26.4): bundle ids, sites, and
  time per hour. So most of Screen Time and combined budgets work, too.
  Elsewhere the apps are picked by hand, and there is no list of hours.
- **iOS runs none of our code while another app is in front.** It wakes us when a
  schedule starts or ends, or when an amount of use is reached. The core has to
  hand out a plan ahead of time, where it now decides every second.
- **Not possible**: parts of apps (Shorts in the YouTube app), numbers of videos
  in apps, and titles, except in Safari with our extension.
- **The user can always switch it off** in Apple's settings. There is no way round
  that, and clockblock says so.
- **The biggest doubt**: does iOS wake us on time, and does the core fit in the
  6 MB it then has? Only a real iPhone can tell. That is the first slice.
- **It costs money**: the paid developer program (99 USD a year), even to run it
  on one's own iPhone.

## 2. What Apple allows

### Permission
- **`individual` authorization** ([iOS 16](https://developer.apple.com/documentation/familycontrols/familycontrolsmember/individual))
  is meant for someone who limits themself. They confirm with
  [Face ID or Touch ID](https://developer.apple.com/documentation/familycontrols/authorizationcenter).
  The phone needs a passcode, an iCloud account, and a network at that moment
  ([errors](https://developer.apple.com/documentation/familycontrols/familycontrolserror)).
- **With `individual`, the user may delete the app and sign out of iCloud**
  ([`requestAuthorization(for:)`](https://developer.apple.com/documentation/familycontrols/authorizationcenter/requestauthorization(for:))).
  `child` is stricter, and needs a parent in the same Family Sharing group.
- **They can take it back at any time in Settings.** All blocks end at once, and
  apps picked by hand must be
  [picked again](https://developer.apple.com/documentation/familycontrols/familyactivityselection).
  The app may only notice after a restart *(others)*.
- For clockblock that is `UserKillable`, as with the browser extension. The
  device reports it as a problem, and the others see it.

### Account and entitlements
- **Family Controls needs the paid Apple Developer Program**, also for one's own
  iPhone. Free accounts can't have the capability
  ([table](https://developer.apple.com/help/account/reference/supported-capabilities-ios)).
  It is [99 USD a year](https://developer.apple.com/support/enrollment/).
- **To develop, that is enough**: switch the capability on in Xcode. Nobody has to
  approve it.
- **To distribute (TestFlight, Ad Hoc, App Store), Apple must approve it**
  ([request](https://developer.apple.com/documentation/familycontrols/requesting-the-family-controls-entitlement)),
  for the app and again for each extension. It takes from days to more than a
  month *(others)*.
- **Reading usage has its own entitlement**,
  [App and Website Usage](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.family-controls.app-and-website-usage)
  (iOS 26.4), also a switch in Xcode. Whether it needs its own approval to
  distribute is unclear: other projects say both.
- The [App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/)
  add three things. The app must work without push (4.5.4). VPN apps come from
  organizations only (5.4). Nobody may charge for Screen Time access (4.10).
- In the App Store, an individual's
  [legal name](https://developer.apple.com/programs/enroll/) is shown as the
  seller.

### What we can see
| | In the EU, with the user's yes (iOS 26.4) | Elsewhere, or without it |
|---|---|---|
| Which apps are installed | [bundle ids](https://developer.apple.com/documentation/familycontrols/familyactivitydata), and the token that blocks each | nothing. The user picks apps, sites and categories from [Apple's list](https://developer.apple.com/documentation/familycontrols/familyactivitypicker); we get tokens without names |
| Time used | [per app and per site, by hour](https://developer.apple.com/documentation/deviceactivity/deviceactivitydata/activitydata(filteredby:using:)) | only that an amount was reached |
| More | how often an app was the first after a pickup, notifications, the longest stretch | nothing |
| Titles, pages, from when to when | no | no |
| Show it in the app | yes | [a view drawn by an extension](https://developer.apple.com/documentation/deviceactivity/deviceactivityreport) (iOS 16) that may pass nothing on |

About reading real usage
([`approvedWithDataAccess`](https://developer.apple.com/documentation/familycontrols/authorizationstatus/approvedwithdataaccess)):
- **It works for phones in the EU with an EU Apple Account.** Development builds
  have it everywhere.
- **Only one app per phone can hold it.** If the user gives it to another app,
  ours loses its permission.
- The prompt is all or nothing: with it, or not at all *(others)*.
- The answer can include the user's iPad or Mac, so the device has to be
  filtered. Asking for the installed apps can hang; Furlough gives up after 12 s
  *(others)*.
- How fresh the numbers are, and whether an extension may read them *(to test)*.

### What we can block
All of it stays in force while clockblock isn't running.

| What | Limit | Notes |
|---|---|---|
| [Apps](https://developer.apple.com/documentation/managedsettings/shieldsettings/applications-swift.property) and sites, by token | 50 of each | a "shield" covers them, with our text |
| [Categories of Apple's](https://developer.apple.com/documentation/managedsettings/shieldsettings/applicationcategories-swift.property), or everything | 50 categories, 50 exceptions | clockblock itself is never covered by "everything" |
| [Sites by name](https://developer.apple.com/documentation/managedsettings/webcontentsettings/blockedbyfilter-swift.property) | 50, or all but 50 | turns off private browsing in Safari; Apple's page, not ours *(to test)* |

- Whether several stores of 50 add up *(to test)*. Some of Apple's own apps can't
  be covered *(others)*.
- **The shield** has an icon, a title, a text and
  [two buttons](https://developer.apple.com/documentation/managedsettingsui/shieldconfiguration).
  It is still: no countdown, no camera, no text field.
- **A button can open clockblock from
  [iOS 26.5](https://developer.apple.com/documentation/managedsettings/shieldactionresponse/openparentalcontrolsapp)
  on.** Before that, only a notification to tap can.
- The extension that draws the shield knows the app's name, but may
  [not use the network or pass anything on](https://developer.apple.com/documentation/managedsettingsui/shieldconfigurationdatasource).
- **Filtering the network** sees sites, not apps. A content filter is only for
  [supervised or children's devices](https://developer.apple.com/documentation/technotes/tn3134-network-extension-provider-deployment).
- **A [URL filter](https://developer.apple.com/documentation/networkextension/url-filters)
  (iOS 26) has no such limit**, and can block a path, such as
  `youtube.com/shorts`. It covers what loads through WebKit or `URLSession`, so
  Safari and many apps. iOS decides by itself, with a list we give it and a
  lookup server (PIR) that somebody has to run. The app isn't told what was
  opened. Whether it catches a change of page within a site *(to test)*. A
  possible addition for sites, not a replacement for Screen Time.
  Two things speak against it. The server's address
  [is fixed in the app](https://developer.apple.com/documentation/networkextension/neurlfiltermanager/setconfiguration(pirserverurl:pirprivacypassissuerurl:pirauthenticationtoken:controlproviderbundleidentifier:)),
  so whoever hosts their own has to build their own app. And the app refreshes
  the list on the phone [every 45 minutes at most](https://developer.apple.com/documentation/networkextension/neurlfiltermanager/prefilterfetchinterval),
  too slow for a budget that runs out.

### What wakes us
- **An extension of ours, the monitor, is called**
  [when a set time starts or ends](https://developer.apple.com/documentation/deviceactivity/deviceactivitymonitor),
  or when a set amount of use of some apps, sites or categories
  [is reached](https://developer.apple.com/documentation/deviceactivity/deviceactivityevent).
  Only while the phone is
  [in use](https://developer.apple.com/documentation/deviceactivity/deviceactivitycenter),
  which is fine for blocking.
- **At most [20 such times](https://developer.apple.com/documentation/deviceactivity/deviceactivitycenter/monitoringerror/excessiveactivities)
  at once**, each from
  [15 minutes](https://developer.apple.com/documentation/deviceactivity/deviceactivitycenter/monitoringerror/intervaltooshort)
  to [one week](https://developer.apple.com/documentation/deviceactivity/deviceactivitycenter/monitoringerror/intervaltoolong)
  long. Shorter ones work by starting them in the past *(others)*.
- **Amounts of use per time**: Apple gives no limit; one project sets 287
  *(others)*.
- **It isn't reliable.** Since iOS 26, developers report amounts "reached" after
  no use at all, late, or twice, still in 26.5 *(others)*. So the core must check
  each call against the clock.
- **The monitor gets 6 MB of memory** *(others, from crash logs; Apple gives no
  number)*. The core needs 0.3 to 0.9 MB with 25 rules and up to 2 MB of history,
  measured on the Mac on 2026-12-29. Swift and a TLS connection come on top.
- Whether the monitor can use the network: others do it, some say it often fails
  *(to test)*.

### Syncing in the background
There is no connection that stays open. What there is:

| | When | Limits |
|---|---|---|
| The app is open | always | none |
| [Background refresh](https://developer.apple.com/documentation/backgroundtasks/bgapprefreshtask) | when iOS likes | [30 s](https://developer.apple.com/documentation/backgroundtasks/choosing-background-strategies-for-your-app) |
| The monitor is called | right when a budget is being used | if it may use the network *(to test)* |
| [Silent push](https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app) | two or three an hour, not guaranteed | 30 s; needs Apple's push service, so a relay ([push.md](push.md#5-push-relay-ios-later)) |

**Push isn't needed for the first version.** It makes changes from other devices
arrive sooner. Nothing depends on it.

### Safari
- [Web extensions](https://developer.apple.com/documentation/safariservices/creating-a-safari-web-extension)
  work on iOS (15 on), inside an app. The user switches it on in Settings and
  allows it per site; private tabs are a second switch.
- **Ours can be reused in part.** `logic.js` (hosts, sections, videos, what to
  do) has no browser calls and stays as it is. The block page does nearly.
- **`background.js` needs a Safari version.** It must
  [not stay in memory](https://developer.apple.com/documentation/safariservices/optimizing-your-web-extension-for-safari),
  there is [no blocking `webRequest`](https://developer.apple.com/documentation/safariservices/assessing-your-safari-web-extension-s-browser-compatibility),
  no `idle` and no `notifications`. `declarativeNetRequest`, tabs, alarms and
  storage are there.
- It talks to [an extension of the app](https://developer.apple.com/documentation/safariservices/messaging-a-web-extension-s-native-app),
  which answers. The app can't speak first.
- Firefox and Chrome on iOS don't load it.

### Mac and simulator
- Xcode 27.3, for iOS 27, needs **macOS 26.6 or later**
  ([table](https://developer.apple.com/support/xcode/)). On macOS 15 the newest is
  Xcode 26.3, whose iOS 26.2 SDK has neither real usage (26.4) nor the button
  that opens our app (26.5).
- **The simulator doesn't run Family Controls** *(others)*. It is enough for the
  core, the screens and syncing.

## 3. Feature by feature

| Feature | On iOS | How, and why |
|---|---|---|
| Budget per day or week | **Yes** | iOS calls when the remaining time is used, and we cover the apps. To about a minute, if the calls are right *(to test)* |
| Budget over a longer time | **Yes** | the core counts, and sets what is left for this week |
| Budget per hour | **Differently** | 24 hours are more than the 20 times allowed: one that repeats every hour, or set again each hour *(to test)* |
| Budget per visit | **No** | an app isn't told when another opens or closes. Safari only |
| Budget by number of videos | **No** in apps | Apple counts time. In Safari, with our extension |
| Schedule | **Yes** | each start and end is one of the 20 times. The core sets the next ones |
| Focus | **Yes** | cover everything but up to 50 apps. No Do Not Disturb, no black and white. The reverse works: [a Focus of iOS can start ours](https://developer.apple.com/documentation/appintents/setfocusfilterintent) (iOS 16) |
| Pause: wait, sentence, code, camera | **Differently** | the shield has a button that opens clockblock, the pause happens there, and the app is then free for the usual time. The user goes back to it themself |
| Warning before the end | **Yes** | a notification |
| Parts of apps | **No** | Apple works with whole apps. Sections of sites in Safari, with our extension |
| Earned time | **Yes** by time, **no** by cards | iOS counts the useful apps like the others. Anki on iOS has no add-ons; what is learnt on the computer counts through sync |
| Screen Time, by hour | **In the EU** | hours per app and site. Elsewhere only a drawing by Apple's extension, which stays on the phone |
| Titles and the timeline | **No** | Apple gives neither titles nor from–to. In Safari, with our extension |
| Combined budgets | **Differently** | this phone's time reaches the others when we are woken. Theirs reaches the phone then too, so it can block late, never forget |
| Emergency bypass | **Yes** | from the app and from the shield's button. The monitor covers the apps again when it ends |
| "Why is this blocked?" | **Yes** | the shield names the rule; the app explains |
| Rules, changes with a delay, categories | **Yes** | the core, as everywhere |
| Test blocks, dev mode | **Yes** | a test block needs 15 minutes or the trick above |
| Widget | **Yes** | |
| Counter over other apps, "instead, open…" | **No**, **differently** | nothing may float over other apps. Another app opens from ours, if it has a link |
| Hard to switch off | **No** | [`denyAppRemoval`](https://developer.apple.com/documentation/managedsettings/applicationsettings/denyappremoval-swift.property) exists, but Apple's switch in Settings ends everything |

## 4. How it would work

```
              ┌────────────── App Group ──────────────┐
              │ clockblock.db      shield texts       │
              └───▲───────────▲──────────────▲────────┘
        core      │     core  │              │ reads
   ┌──────────────┴──┐ ┌──────┴────────┐ ┌───┴──────────────┐
   │ app (SwiftUI)   │ │ monitor       │ │ shield: its look │
   │ rules, pauses,  │ │ woken by iOS  │ │ and its buttons  │
   │ sync            │ │ for a moment  │ │ (two extensions) │
   └─────────────────┘ └───────────────┘ └──────────────────┘
```

**The core decides, Swift only sets things up.** Each time something of ours runs,
in the app or the monitor, it does the same four things:
1. open the core;
2. tell it what happened: the time, an amount reached, hours read from Apple;
3. take the desired state and the plan from it, and hand both to iOS;
4. write and close.

It gives the same result however often it is called. That matters, because iOS
sometimes calls twice.

**What the core needs, that it doesn't have.** All of it can be tested on the
computer, with the fake clock:
- **A plan**: the next moments when something changes, and for each budget its apps
  and how much is left, combined with the other devices. The pieces are there
  (`next_change`, `resets_in_secs`); today `tick` finds out by looking every
  second.
- **Amounts, not seconds**: "at least 20 minutes of this budget since 4:00", and
  "YouTube: 12 minutes between 14:00 and 15:00". A new number for an hour
  replaces the old one, so nothing counts twice.
- **Hours in the timeline.** The history keeps from–to, and Screen Time is worked
  out from it ([ADR 0043](adr/0043-history.md)). Apple only gives hours. So the
  apps of an hour are laid one after the other within it, marked as placed by us,
  as was done once with old totals. Their length is right, their place isn't: time
  on the phone and the Mac at once can then only be estimated.
- **Doubting iOS**: an amount can't be larger than the time that went by. If it
  is, don't block, and set it again.
- **Surviving the end of the process**: pauses got past and test blocks are only
  in memory. They have to be written.
- **One at a time**: the app and the monitor use the same database, but each
  `Engine` believes it is alone. A file lock, and never kept while iOS suspends
  us: it [ends apps that do](https://developer.apple.com/documentation/xcode/sigkill)
  (`0xdead10cc`).

**Which app is "YouTube"?** Rules and categories keep naming apps by id, as
everywhere.
- In the EU the phone finds the token for each bundle id by itself. The premade
  categories get the iOS ids.
- Elsewhere the user picks "Videos on this iPhone" once per category.
- Tokens only mean something on that phone. They are never synced.

**Privacy.** Real usage covers everything on the phone. The adapter drops what the
settings leave out before the core sees it, as on the other devices. It asks for
this device only, and the app says in plain words what Apple's prompt gives us.

**Honest about itself.** The phone reports `UserKillable`, amounts in steps
(`Precision::Threshold`), and each rule it can't apply, such as one on Shorts.
The other devices show it, as they do now.

## 5. Plan

Each slice works by itself, and is tried on a phone before the next.

### Slice 0: a prototype that answers the doubts
A small Swift app with the monitor and the two shield extensions, on a real
iPhone, signed for development. One screen: choose an app, set a time, read the
log. It stays in the app behind dev mode, because Apple's bugs come and go with
each version.

| | Question | Good enough | Otherwise |
|---|---|---|---|
| 1 | **Does iOS wake us on time?** 5 minutes for one app, a call each minute, ten runs over several days, clockblock closed | the app is covered at most a minute late, 9 times out of 10. Wrong early calls are recognised | larger steps, and a check against real usage |
| 2 | **Does the core fit in the monitor?** Open, plan, write, close with 25 rules | under 4 MB in all | the monitor gets a prepared list, and the core runs in the app only |
| 3 | Does the prompt for real usage appear, with ids and tokens that match? | yes, for all installed apps | picking by hand, everywhere |
| 4 | How fresh is real usage, and may the monitor or a background refresh read it? | within 5 minutes | read it when the app opens |
| 5 | Can the monitor reach a server? | in 3 s, 9 times out of 10 | combined budgets go by the last known total |
| 6 | Does the shield's button open clockblock? | yes | a notification |
| 7 | One time that repeats every hour? More than 50 apps over several stores? A site by name: whose page, which browsers? | yes | set again each hour; Apple's categories |
| 8 | What do we notice when the permission is taken back? | at the next call or start | say so in the docs |

**If 1 fails and can't be repaired by checking, the plan stops there**: a blocker
that blocks at random is worse than none. The Safari extension and an app that
only shows and edits rules would still make sense.

Without a phone, the core for iOS and the first item of slice 1 can already be
built.

### Then
1. **Core for iOS**: the plan, the amounts, the lock and what must survive, with
   tests. `mobile/` as a static library for `aarch64-apple-ios` and its simulator,
   with Swift bindings (UniFFI, as [ADR 0033](adr/0033-android-app.md) foresaw).
2. **Blocking**: schedules, focus, budgets by time, the shield and its text, the
   bypass. Rules come by importing a file, as at first on Android.
3. **Sync and combined budgets**: join a server, sync when the app opens, on each
   call if question 5 says so, and in the background.
4. **The app**: Today, Screen Time by hour, Rules, More, as on Android. The
   drawing code of the Mac's control center (SwiftUI) can partly be shared.
5. **Pauses**: wait, sentence, code, camera. The Mac's camera comes with it
   ([ADR 0048](adr/0048-harder-pauses.md)).
6. **Safari**: the extension, with sections, videos and titles.
7. **Push**: the relay ([Q13](open-questions.md)), once the server can push.
8. **For others**: TestFlight, then the store. It needs Apple's approval, the
   license settled ([Q1](open-questions.md)), and a demo mode, since a reviewer
   outside the EU sees no usage.

## 6. Other iOS blockers

Read on GitHub on 2026-12-29. Nothing was run, no code is copied.

| | License | What is worth knowing |
|---|---|---|
| [Foqos](https://github.com/foqos-community/foqos) | MIT | profiles started and stopped with NFC tags or QR codes. The shield's button gives a few minutes, noted in shared storage, and a set time takes them back. Sites are blocked by name. Measures nothing |
| [Furlough](https://github.com/zach-short/furlough) | MIT | closest to clockblock: daily budgets, windows, changes that loosen wait a day. One function decides and applies, called from everywhere, like our desired state. Small pure code in the extensions because of the memory. Reads real usage in the EU |
| [react-native-device-activity](https://github.com/kingstinct/react-native-device-activity) | MIT | a library, with a long list of Apple's quirks. Its extensions use the network |
| [libre-screen-time](https://github.com/bevry-vibes/libre-screen-time) | its own | estimates usage from many amounts, every 5 minutes |

**What we take, as ideas**: one step that decides and applies, called from
everywhere; calls that may come twice; ending an exception with a set time that
started in the past; asking Apple for each extension early; a demo mode for the
review (Furlough was refused once for want of a video).

**What we do differently**: rules shared with the other devices, budgets combined
with them, and the server is the user's own.

## 7. What the owner decides or does

**To do, before slice 0**
1. Update the Mac to macOS 26.6 or later, and install Xcode 27.3.
2. Join the Apple Developer Program (99 USD a year).
3. Have an iPhone or iPad with iOS 26.5 or later, a passcode and an EU Apple
   Account.

**To decide**
| | Proposed |
|---|---|
| Ask for real usage? All or nothing, and one app per phone | Yes, in the EU. Without it there is no Screen Time page and no exact counting |
| Oldest iOS | 26.5, for the button that opens clockblock |
| Push and its relay | later; the first version does without |
| Pay for the developer program? | Decided (owner, 2026-12-29): yes, once iOS is next |
| When to ask Apple for distribution | after slice 0, before slice 4: it takes weeks, and costs nothing if unused |
| License, before others can install it | Q1. A GPL app in Apple's store needs the consent of every author, so no borrowed GPL code in `core/`, `model/` or the iOS app |

**Without paying**, two smaller things are possible. A Safari extension has no
Screen Time in it. And [Shortcuts](https://support.apple.com/en-au/guide/shortcuts/apde31e9638b/ios)
can run something when a chosen app opens, which the user sets up app by app.
Neither blocks for real.
