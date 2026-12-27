#!/bin/sh
# Packages the Mac app for others to download (ADR 0044): the daemon, the
# command line and the menu-bar helper, with a script that installs them.
# Never with dev mode. Needs cargo or Nix, and the Xcode Command Line Tools
# (not `nix develop`, whose own SDK hides Apple's swiftc).
# Output: target/package/clockblock-<version>-macos-<arch>.zip
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
arch=$(uname -m)
name="clockblock-$version-macos-$arch"
out="target/package/$name"
# A target of its own: what is installed here may be a dev build.
build="cargo build --release --locked -p clockblock-desktop --target-dir target/publish"
if command -v cargo >/dev/null 2>&1; then
  $build >&2
else
  nix --extra-experimental-features 'nix-command flakes' shell --inputs-from . nixpkgs#cargo nixpkgs#rustc -c $build >&2
fi
app=$(CLOCKBLOCK_SIGN_IDENTITY='' clients/macos/build.sh)
rm -rf "$out" "$out.zip"
mkdir -p "$out/bin"
for b in clockblockd clockblockctl clockblock-nmh; do
  cp "target/publish/release/$b" "$out/bin/"
  # Libraries of this computer's own would be missing on another.
  if otool -L "$out/bin/$b" | tail -n +2 | grep -v '^	/usr/lib/\|^	/System/'; then
    echo "$b needs the libraries above, which other Macs don't have" >&2
    exit 1
  fi
done
ditto "$app" "$out/Clockblock.app"
# Started from the package, with data of its own: it runs, it is this
# version, and it has no dev mode.
data=$(mktemp -d)
CLOCKBLOCK_DIR="$data" "$out/bin/clockblockd" >"$data/log" 2>&1 &
daemon=$!
trap 'kill $daemon 2>/dev/null; rm -rf "$data"' EXIT
sleep 2
CLOCKBLOCK_DIR="$data" "$out/bin/clockblockctl" status >&2
if CLOCKBLOCK_DIR="$data" "$out/bin/clockblockctl" dev on >&2; then
  echo "this build has dev mode: not for publishing" >&2
  exit 1
fi
cat > "$out/install.sh" <<'I'
#!/bin/sh
# Installs or updates clockblock for the current user. No sudo.
set -eu
cd "$(dirname "$0")"
# This alpha isn't notarised by Apple, so macOS would refuse to open it.
# Running this script is you trusting this download.
xattr -dr com.apple.quarantine . 2>/dev/null || true
bin/clockblockctl install --from bin --helper Clockblock.app
I
chmod +x "$out/install.sh"
ditto -c -k --norsrc --noextattr --keepParent "$out" "$out.zip"
echo "$out.zip"
