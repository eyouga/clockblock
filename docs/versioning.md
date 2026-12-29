# Versioning and compatibility

[ADR 0015](adr/0015-version-everything-handshake.md).

## 1. What is versioned

| Thing | Version form | Where | Migration |
|---|---|---|---|
| Network protocol | `major.minor` | handshake | none; negotiated |
| Local IPC protocol | `major.minor` | IPC handshake | none; negotiated |
| Feature flags | names | handshake | n/a |
| Rule schema | integer per rule type | `rules.schema_version` | server migrates stored rules forward |
| Event format | integer | event `v` | server accepts N and N-1 |
| Message schemas | integer | message `v` | per message |
| Server DB schema | migration number | migrations table | forward-only |
| Client DB schema | migration number | SQLite `user_version` | forward-only |
| Bundle (export/import) | `clockblock.bundle/vN` | file header | importer upgrades older bundles |
| Preset lists | `name@N` | preset metadata | users choose when to adopt new versions |
| App releases | SemVer | binaries | n/a |

## 2. Compatibility policy

- Protocol **minor** bumps are backward compatible (additive fields/messages).
- Protocol **major** bumps may break; server supports **current and previous
  major**.
- Unknown fields are ignored; unknown message types answered with
  `{"type":"unsupported"}`.
- Server announces deprecations in `welcome.deprecation`; UI surfaces them on
  device pages and on the client.
- Admins can set `min_client_version`.
- A rule using a feature a client lacks is marked `pending_client_update` for
  that device, never silently dropped. In v0 the device reads a synced scope
  item by item: what it can't read keeps the version it had, is named in its
  sync status ("update clockblock here"), and is asked for again once the app
  has been updated.
- Server never downgrades the DB; refuses to start on an unknown newer schema.

## 3. CI

- Matrix: server `HEAD` × client `{HEAD, last minor, last major}`, and
  client `HEAD` × server `{HEAD, last minor}`.
- Golden files for bundles and messages per schema version.
- Migration tests: every DB migration from a seeded old schema.
