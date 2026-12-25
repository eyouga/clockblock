#!/bin/sh
# Builds the server's container image from the last commit and pushes it to a
# registry, then prints the reference to deploy, by digest (ADR 0040).
#
#   scripts/push-server-image.sh <registry>/<owner>/clockblock-server [<tag>]
#   scripts/push-server-image.sh          only builds, and prints the digest
#
# The tag is <version>-<commit> unless given. Releases go through
# .github/workflows/server-image.yaml, which calls this.
#
# Sign in once first, with a token that can write packages:
#   nix run nixpkgs#skopeo -- login <registry>
set -eu
dest=${1:-}
cd "$(dirname "$0")/.."
if [ -n "$(git status --porcelain)" ]; then
  echo "$0: uncommitted changes: the image's tag names a commit, so commit first" >&2
  exit 1
fi
nix() { command nix --extra-experimental-features 'nix-command flakes' "$@"; }
# The nixpkgs this repository pins. No signature policy: the image was just built here.
skopeo() { nix shell --inputs-from . nixpkgs#skopeo -c skopeo --insecure-policy "$@"; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
nix build .#server-image -o "$tmp/image"
tag=${2:-$(nix eval --raw .#server-image.imageTag)}
# Through a local layout, so the digest is known before anything is sent.
skopeo copy --quiet --digestfile "$tmp/digest" "docker-archive:$tmp/image" "oci:$tmp/layout:$tag"
if [ -n "$dest" ]; then
  skopeo copy --quiet --preserve-digests "oci:$tmp/layout:$tag" "docker://$dest:$tag"
fi
echo "${dest:+$dest:}$tag@$(cat "$tmp/digest")"
