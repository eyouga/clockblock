#!/bin/sh
# Builds clockblock and installs it for the current macOS user:
# daemon + menu-bar helper as LaunchAgents, browser native-messaging host.
# Needs Nix (for the Rust toolchain) and the Xcode Command Line Tools.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
if command -v cargo >/dev/null 2>&1; then
  cargo build --release
else
  nix --extra-experimental-features 'nix-command flakes' shell nixpkgs#cargo nixpkgs#rustc -c cargo build --release
fi
app=$(clients/macos/build.sh)
xpi=$(clients/browser/build.sh)
target/release/clockblockctl install --from target/release --helper "$app"
cat <<MSG

Browser extension (Zen or Firefox), once:
  1. open about:config and set xpinstall.signatures.required to false
  2. open about:addons, click the gear, "Install Add-on From File…", pick
     $xpi
MSG
