# 0002 — Own project, forked from ActivityWatch

- Status: Accepted
- Date: 2026-11-06

## Context
ActivityWatch provides mature tracking (watchers, data model, Rust server,
categories) but explicitly leaves blocking out and is local-first. clockblock
needs auth, multi-user, a central server and blocking, which reshape the
client server substantially.

## Decision
clockblock is its own project. It reuses ActivityWatch code where it fits
(aw-server-rust crates, watcher approaches, aw-watcher-web, category model) and
upstreams improvements that fit ActivityWatch's vision. If visions diverge,
clockblock stays independent.

## Alternatives considered
- Contribute everything upstream — conflicts with upstream's local-first and
  no-blocking stance.
- Build from scratch — wastes proven tracking code.

## Consequences
- MPL-2.0 obligations for modified files ([open-questions](../open-questions.md) Q1).
- Must track upstream changes worth merging.
