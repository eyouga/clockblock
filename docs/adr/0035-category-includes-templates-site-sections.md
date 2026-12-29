# 0035 — Categories: includes, exclusions, premade templates, site sections

- Status: Proposed
- Date: 2026-12-14
- Amended by: [0043](0043-history.md) (the page goes to the timeline, not to rules), [0054](0054-ios-app.md) (proposed: on iOS, sections of sites work in Safari; those of apps don't)
- Related: [rules.md §1](../rules.md#1-categories-and-matchers), [rules.md §6.2](../rules.md#62-direction), [ADR 0030](0030-macos-and-firefox-mechanisms.md), [ADR 0031](0031-android-mechanism.md)

## Context
Three problems came up while using M1–M3:

1. One service is several apps and domains (Instagram: the Android app,
   Instagram Lite, `instagram.com`). Adding them one by one to every rule
   or category is tedious, and categories could not contain other
   categories.
2. Presets were a **live, read-only link**: a category named
   `preset: clockblock/social@1` got the preset's list, and the user could
   add to it but never remove from it. Editing a suggestion should be
   normal editing.
3. Services such as Instagram, X or Facebook mix a feed (the part worth
   limiting) with messages (often not). On the web they are different
   paths of one site (`instagram.com/direct`), which domain matchers could
   not tell apart.

## Decision

### Categories contain categories, and can leave things out
- A category gets `includes` (other category ids) and `excludes`
  (matchers). It matches a target when one of its matchers or one of its
  included categories matches, and none of its `excludes` does. So
  "Instagram feed" can be `includes: [instagram]`,
  `excludes: [{domain: instagram.com/direct}]`, and "Social" can include
  "Instagram" and "X".
- Includes form a graph without cycles. Applying a bundle refuses an
  unknown include or a cycle. If waiting changes still produce one later
  (one half of a swap applied, the other delayed), the core does not fail:
  an unknown include matches nothing and a cycle is cut where it closes.
- **Direction** (rules.md §6.2) stays structural. A category change
  **grows** what it matches (added matchers or includes, removed
  excludes), **shrinks** it (the reverse), or both. Its use is the use of
  the category itself and of every category that includes it, directly or
  not, before or after the change. Growing tightens what restricts and
  loosens what relaxes; shrinking the reverse; anything mixed is a loosen.
  So removing a site from "Instagram" waits like a loosen when a budget
  limits "Social", which includes it.

### Premade categories are templates, copied
- The built-in lists become **templates**, one file per topic or service
  in `core/presets/categories/` (joined at build time; a README there
  guides contributors); pickers offer the latest version of each. Picking
  one copies its matchers (and excludes) into an ordinary category
  the user edits freely. Nothing stays linked. The category records
  `template: clockblock/instagram@1` only as provenance, so a client can
  later suggest what a newer version adds; nothing ever changes on its
  own.
- Templates are grouped: topics (Social, Video, Games, News, Shopping) and
  services (Instagram, X, TikTok, YouTube, Reddit…). A service may come
  with sections: "Instagram", "Instagram without messages", "Instagram
  messages".
- `preset:` in a bundle (bundle schema 1) still reads, as a copy of that
  template: applying such a bundle stores the template's matchers plus the
  category's own, with `template` set. Stored categories that still name a
  preset are converted the same way when the core opens. The set of
  matched targets is unchanged, so this is a neutral change.
- **Suggestions**: `presets.suggest {targets}` returns the service
  templates that contain any of the given apps or sites. Clients ask when
  the user creates a category ("Start from") and when they add an app or
  site to a rule or category ("Instagram also uses instagram.com and
  Instagram Lite. Use the Instagram category?").

### Site sections
- A `domain` matcher (and a `{domain: …}` rule target) may carry a
  **path**: `instagram.com/direct`. It covers that path and below
  (`/direct/t/123`, not `/directory`), on the domain and its subdomains,
  ignoring case, the query and the fragment. A domain without a path
  covers every path, as before.
- On the wire a domain target keeps its shape, `{kind: domain, host}`;
  `host` may now be a **site**: a host followed by a path
  (`instagram.com/direct`). Enforcers pick the most specific entry: the
  longest host, then the longest path. A client that predates sections
  never matches such an entry, so the less specific entry applies to it:
  it fails closed.
- The desired state gains `sections`: every site with a path that a
  category or rule names. The browser extension enforces with the full
  URL, which never leaves it. For activity and explanations it reports
  only the host plus the **longest section** the URL is in, or the host
  alone. So the core never learns which page was open, only which named
  section: the "which site, never the page" promise of ADR 0030 holds.
  Screen time then lists `www.instagram.com/direct` apart from
  `www.instagram.com`, and budgets on "Instagram feed" stop counting in
  messages.
- Fix found on the way: the core dropped desired-state entries whose level
  equals the default, but an entry also matters when a less specific entry
  covers it (`music.youtube.com` allowed under a blocked `youtube.com`).
  Such entries are now kept.

### Not decided here
Sections of **Android apps** (the Reels screen of Instagram): this needs the
accessibility service to read screen identifiers, which ADR 0031 rules out
today. It needs its own ADR, opt-in per app. Until then a service's Android
app counts as a whole, and the "without messages" templates say so.
iOS cannot tell sections apart at all (Screen Time works on whole apps).

## Consequences
- One "Instagram" category covers its apps and sites; rules and bigger
  categories name it once.
- Premade lists are a starting point the user owns: removing a site is an
  edit (with the usual wait if it loosens).
- Exports contain the copied matchers, longer than `preset:` but
  self-contained: a bundle means the same on any version.
- Web feed and messages can have different rules; the app on Android cannot
  yet.
- Path matching ignores case, so `/Reels` cannot dodge `/reels`; a site
  whose paths differ only by case cannot be told apart (none known).
