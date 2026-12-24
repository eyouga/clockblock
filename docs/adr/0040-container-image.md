# 0040 — Container image: one static binary, built with Nix

- Status: Proposed
- Date: 2026-12-24
- Related: [server.md §6](../server.md#6-operations), [0037](0037-server-stack.md), [roadmap.md M4](../roadmap.md#m4--sync-server)

## Context
The owner's cluster is back and the server should run there. It needs a
container image. The owner builds only through the Nix dev shell, on a Mac,
with no Docker; the cluster is amd64. The project has no public repository
yet, so no CI and no public registry.

## Decision
- `flake.nix` builds the image: `packages.<system>.server-image` (amd64) and
  `server-image-arm64`, from Linux or macOS.
- The binary is cross-compiled to `<arch>-unknown-linux-musl` with Rust's own
  `rust-lld`: static, no C toolchain. This holds as long as the server has no
  C dependency (today: none; rustls or a SQLite would change that).
- The image holds the binary and nothing else. It runs as a non-root user,
  writes nowhere, listens on `0.0.0.0:8080`, and starts `serve --migrate`: one
  instance is the v1 design, so there is no separate migration job to order.
- The tag is `<version>-<commit>`. Deployments pin the digest.
- `scripts/push-server-image.sh` pushes to whatever registry it is given and
  prints the reference with its digest. No registry is built in.
- The build doesn't run the tests (they need PostgreSQL): `cargo test
  --workspace` before pushing an image.

## Alternatives considered
- Dockerfile: the usual way, and self-hosters may expect one, but it needs a
  Linux builder on the Mac and pins less. Can be added next to this one.
- nixpkgs' `pkgsCross.musl64`: builds a whole C cross toolchain on macOS for a
  program without C.
- A distroless or Alpine base: adds files to patch; a static binary needs none
  of them. TLS roots will be compiled in when the server makes outgoing HTTPS
  requests (OIDC).

## Consequences
- No shell in the container: debugging goes through logs, the probes and the
  binary's own commands.
- musl's resolver reads `/etc/resolv.conf` only; enough for cluster DNS.
