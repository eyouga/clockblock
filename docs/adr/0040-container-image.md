# 0040 — Container image: one static binary, built with Nix

- Status: Proposed
- Date: 2026-12-24
- Related: [server.md §6](../server.md#6-operations), [0037](0037-server-stack.md), [roadmap.md M4](../roadmap.md#m4--sync-server)

## Context
The owner's cluster is back and the server should run there. It needs a
container image. The owner builds only through the Nix dev shell, on a Mac,
with no Docker; the cluster is amd64. Since 2026-12-25 the project is public
on GitHub, which can build and host images.

## Decision
- `flake.nix` builds the image: `packages.<system>.server-image` (amd64) and
  `server-image-arm64`, from Linux or macOS.
- The binary is cross-compiled to `<arch>-unknown-linux-musl` with Rust's own
  `rust-lld`: static. The only C is in `ring` (TLS, since
  [0041](0041-web-sign-in-and-hardening.md)); clang alone compiles it, without
  a sysroot. Another C dependency (a SQLite) may need a real cross toolchain.
- The image holds the binary and nothing else. It runs as a non-root user,
  writes nowhere, listens on `0.0.0.0:8080`, and starts `serve --migrate`: one
  instance is the v1 design, so there is no separate migration job to order.
- Published images come from GitHub: pushing a tag `server-v<version>` runs
  `.github/workflows/server-image.yaml`. It refuses a version other than
  Cargo.toml's, runs the model's and the server's tests (on PostgreSQL 18; the
  dev shell has 17), starts the built binary, then publishes `ghcr.io/eyouga/clockblock-server:<version>`
  and prints it with its digest, which deployments pin. amd64 only for now.
- `scripts/push-server-image.sh` does the publishing, and works by hand with
  any other registry; the tag is then `<version>-<commit>`. It runs no tests.
- How a given cluster deploys the image lives with that cluster, not here.

## Alternatives considered
- An image on every push to `main`: a registry full of images nobody runs, and
  no version to follow for whoever updates a deployment.
- A registry of the owner's own: other self-hosters couldn't reach it.
- Dockerfile: the usual way, and self-hosters may expect one, but it needs a
  Linux builder on the Mac and pins less. Can be added next to this one.
- nixpkgs' `pkgsCross.musl64`: builds a whole C cross toolchain on macOS for a
  program without C.
- A distroless or Alpine base: adds files to patch; a static binary needs none
  of them. The public TLS authorities are compiled in.

## Consequences
- A server release needs its version raised in `Cargo.toml`, which every crate
  of the workspace shares.
- No shell in the container: debugging goes through logs, the probes and the
  binary's own commands.
- musl's resolver reads `/etc/resolv.conf` only; enough for cluster DNS.
