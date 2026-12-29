# Premade categories

The templates people pick from when they create a category, or that
clockblock suggests when they add an app or site ([ADR 0035](../../../docs/adr/0035-category-includes-templates-site-sections.md)).
Picking one **copies** it: later changes here never touch anyone's
categories. Adding or improving one is a small, welcome contribution.

## Layout

| Path | What |
|---|---|
| `topics/NN-name.yaml` | A topic (`group: Topics`): Social, Video, Music… `NN` sets the order in pickers |
| `services/name.yaml` | One service (`group: Instagram`): the whole service first, then its sections |
| `retired.yaml` | Superseded versions, kept so categories copied from them still show where they came from |

`core/build.rs` joins them into one list the core embeds, so a rebuild picks
up a change. Nothing else needs editing.

## A template

```yaml
- preset: clockblock/instagram-except-messages@1   # clockblock/<name>@<version>
  group: Instagram          # Topics, or the service's name
  name: Instagram, except messages
  description: Messages on instagram.com are left out. The Android app counts as a whole.
  matchers:                 # what it covers
    - { kind: domain, pattern: instagram.com }
    - { kind: app_id, pattern: com.instagram.android }
  excludes:                 # optional: left out even when a matcher covers it
    - { kind: domain, pattern: instagram.com/direct }
```

- `domain`: a site, covering its subdomains (`youtube.com` covers
  `m.youtube.com`). With a path it covers that part of the site and below
  (`youtube.com/shorts`); only browsers with the extension tell paths apart.
  Write it lower-case, without `https://` or `www.`.
- `app_id`: a macOS bundle id or an Android package, as the system names it.
  - macOS: `osascript -e 'id of app "Discord"'` → `com.hnc.Discord`
  - Android: the `id=` in the app's Play Store or F-Droid link, or
    `adb shell pm list packages | grep -i discord`
  - A part of an Android app: `com.google.android.youtube/shorts`. Only names
    the app can recognise work
    ([ADR 0045](../../../docs/adr/0045-parts-of-android-apps.md)).
- `description`: say what it covers, in a sentence. Quote it if it contains
  `: ` (YAML would read a mapping).
- A section that cannot be told apart in an app says so ("The Android app
  counts as a whole").

## Versions

A published version's `matchers` and `excludes` never change: a category
copied from `@1` must keep meaning what it meant. To add or remove apps or
sites, move the old entry to `retired.yaml` unchanged and add `@2` in its
place. `name`, `group` and `description` may be edited in place.

## Checking

```sh
cargo test -p clockblock-core presets
```

The tests check that every file parses, ids are unique and well formed,
topics and services sit in the right folder, every current template has a
description, sites are written in their normal form, and every `exclude`
leaves something out.
