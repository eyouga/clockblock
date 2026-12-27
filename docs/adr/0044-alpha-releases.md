# 0044 — Alpha releases: the apps on GitHub

- Status: Proposed
- Date: 2026-12-27
- Related: [packaging.md](../packaging.md), [ADR 0033](0033-android-app.md), [ADR 0036](0036-dev-mode.md), [ADR 0040](0040-container-image.md)

## Context
The server's image is published on GitHub; the apps only exist as builds on
the owner's devices. The owner wants them published too, as an alpha. There
is no Apple Developer ID to notarise with, no store account, and no signed
listing for the extension.

## Decision
- Pushing a tag `apps-v<version>` runs `.github/workflows/apps.yaml`, which
  tests, builds and publishes a GitHub **pre-release** with:
  - `clockblock-<version>-macos-arm64.zip`: the daemon, the command line, the
    menu-bar app and `install.sh` (Apple silicon only for now);
  - `clockblock-<version>-android.apk` (arm64);
  - `clockblock-<version>-firefox.xpi`, unsigned;
  - `SHA256SUMS`.
- The release text is [alpha.md](../alpha.md): how to install, and what an
  alpha means.
- **One version**: the workspace's, in `Cargo.toml`. The Mac app and the APK
  take theirs from it at build time; Android's `versionCode` is
  `major × 1 000 000 + minor × 1 000 + patch`. The extension's manifest has
  its own number, raised when the extension changes.
- Published builds are **plain release builds, without dev mode**. The Mac
  package is started once and refused if it has it.
- **Android is signed with the project's own key**, held by the owner and
  given to the workflow as two repository secrets. Android only updates an app
  signed with the same key, so a tag without the key fails instead of
  publishing something no phone could update. Builds from source keep the
  computer's debug key.
- **macOS is signed ad hoc and not notarised.** `install.sh` takes the
  download's quarantine mark off its own files: running it is the user's
  decision to trust them.
- A pull request that changes the packaging builds everything too, without the
  key and without publishing.

## Alternatives considered
- Notarisation: needs a paid Developer ID. To do before a release for people
  who aren't testers.
- F-Droid at once: it builds from source and wants a license and stable
  versions. The APK's key stays ours either way.
- One tag for the server and the apps: a fix in one would republish the other.
- Signing the Mac app with the owner's development certificate: it carries
  their name, and other Macs don't trust it more than an ad hoc signature.

## Consequences
- After each Mac update, macOS asks for the Accessibility permission again
  (window titles): an ad hoc signature changes with every build.
- Someone who built the Android app from source has to uninstall it before
  installing the published one, which deletes its data.
- Losing the Android key means everyone has to reinstall. It needs a backup
  outside GitHub, whose secrets can't be read back.
- Zen needs `xpinstall.signatures.required` off, and plain Firefox refuses the
  extension, until it is signed by Mozilla.
