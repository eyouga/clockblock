#!/bin/sh
# Builds clockblock and installs it for the current macOS user:
# daemon + menu-bar helper as LaunchAgents, browser native-messaging host.
# Needs Nix (for the Rust toolchain) and the Xcode Command Line Tools.
#
#   --dev   with dev mode (ADR 0036), for alpha testing: anyone at this Mac
#           can then turn it on and undo every rule at once.
set -eu
features=
for arg in "$@"; do
  case $arg in
    --dev) features="--features clockblock-core/dev-mode" ;;
    *) echo "usage: $0 [--dev]" >&2; exit 2 ;;
  esac
done
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
# $features is unquoted on purpose: empty, or two words.
if command -v cargo >/dev/null 2>&1; then
  cargo build --release $features
else
  nix --extra-experimental-features 'nix-command flakes' shell nixpkgs#cargo nixpkgs#rustc -c cargo build --release $features
fi
app=$(clients/macos/build.sh)
xpi=$(clients/browser/build.sh)
target/release/clockblockctl install --from target/release --helper "$app"
if [ -n "$features" ]; then
  echo "This build has dev mode: Settings → Developer, or clockblockctl dev on."
fi
cat <<MSG

Browser extension (Zen or Firefox), once and after each new version
($(sed -n 's/.*"version": "\(.*\)".*/\1/p' clients/browser/manifest.json) now):
  1. open about:config and set xpinstall.signatures.required to false
  2. open about:addons, click the gear, "Install Add-on From File…", pick
     $xpi
MSG
