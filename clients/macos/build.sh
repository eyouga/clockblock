#!/bin/sh
# Builds Clockblock.app (the menu-bar helper) with the Command Line Tools'
# swiftc: no Xcode project needed. Output: clients/macos/build/Clockblock.app
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out="$here/build/Clockblock.app"
rm -rf "$out"
mkdir -p "$out/Contents/MacOS"
cp "$here/Info.plist" "$out/Contents/Info.plist"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../../Cargo.toml")
for key in CFBundleShortVersionString CFBundleVersion; do
  /usr/libexec/PlistBuddy -c "Set :$key $version" "$out/Contents/Info.plist"
done
xcrun swiftc -O -swift-version 5 -target "$(uname -m)-apple-macos14.0" \
  -o "$out/Contents/MacOS/clockblock-helper" "$here"/Sources/*.swift
# Ad hoc by default. macOS then ties permissions (Accessibility, for window
# titles) to this very build and asks again after each update; with a
# certificate of your own (security find-identity -v -p codesigning) in
# CLOCKBLOCK_SIGN_IDENTITY, they stay.
if [ -n "${CLOCKBLOCK_SIGN_IDENTITY:-}" ]; then
  codesign --force --sign "$CLOCKBLOCK_SIGN_IDENTITY" "$out" >&2
else
  codesign --force --sign - "$out" >/dev/null 2>&1 || true
fi
echo "$out"
