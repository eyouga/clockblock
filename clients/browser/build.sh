#!/bin/sh
# Packages the extension as an unsigned .xpi (Zen: about:config →
# xpinstall.signatures.required = false, then about:addons → Install
# Add-on From File). Output: clients/browser/build/clockblock.xpi
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/build"
rm -f "$here/build/clockblock.xpi"
cd "$here"
zip -q -X "build/clockblock.xpi" manifest.json logic.js background.js blocked.html blocked.js \
  popup.html popup.js style.css icon.svg
echo "$here/build/clockblock.xpi"
