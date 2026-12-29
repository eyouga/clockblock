# Server

Single binary, modular monolith ([ADR 0003](adr/0003-modular-monolith.md)),
PostgreSQL only ([ADR 0004](adr/0004-storage.md)).

## 1. Modules

| Module | Owns | Notes |
|---|---|---|
| `auth` | OIDC login, sessions, device tokens, admin claim, back-channel logout, re-validation | [auth.md](auth.md) |
| `directory` | Users, circles, memberships, grants, incoming caps, devices; effective-permission evaluation | [permissions.md](permissions.md) |
| `rules` | Categories, matchers, rules, ownership, versions, presets, import/export | [rules.md](rules.md) |
| `changes` | Change requests, policies, approvals, scheduled application | [rules.md](rules.md#6-change-requests) |
| `ingest` | Owns `events`. Receives events and counter deltas, dedups, validates, then calls `budgets` within the same DB transaction | |
| `budgets` | Owns `counters`, `rollups`, leases, debt ledger, bypass records. Exposes `apply_usage(tx, …)` taking the caller's transaction | [budgets.md](budgets.md) |
| `sync` | Handshake, WebSocket sessions, feature negotiation | [protocol.md](protocol.md) |
| `push` | Alert generation from domain events (bypass used, device silent, rule not enforceable, pending requests, a child's last guardianship ended), push endpoints registry, dispatch (native/UnifiedPush/APNs relay) | [push.md](push.md) |
| `audit` | Append-only audit log of views and changes | |
| `api` | REST (OpenAPI), WebSocket, serves web UI | |
| `ops` | Health, readiness, Prometheus metrics, migrations, retention jobs | |

Built so far: `ops`, `audit`, `auth` (device tokens), `directory` (users,
devices, enrollment codes) and `scope`: the personal scopes, their change
requests and their sync over HTTP, which `rules`, `changes` and `sync` take
over as circles arrive ([ADR 0039](adr/0039-personal-sync.md)), and
`budgets`: each device's counters and their combined time
([ADR 0042](adr/0042-combined-budgets.md)).

Modules communicate through Rust interfaces inside the process, never by
reaching into each other's tables. Cross-module effects use in-process
domain events (e.g. `directory` emits `GrantChanged`; `rules` recomputes
`may_override` and bumps `ruleset_versions`; `push` raises alerts). Each module owns its tables. This keeps a
later split into services possible.

## 2. Storage schema (logical)

Names indicative; final schema in migrations.

```
-- directory
users(id, oidc_sub NULL, oidc_issuer NULL, display_name, is_admin_cached,
      is_minor, birthdate NULL, timezone, status,
      created_by, created_at, disabled_at)                  -- oidc_* NULL = child profile without IdP account
                                                            -- managed is derived from grants + circle_members, never stored (ADR 0027)
account_links(id, user_id, code_hash, issued_by, kind, expires_at, used_at)  -- kind: link_oidc | link_guardian
circles(id, name, preset, settings jsonb, created_by, created_at)
circle_members(circle_id, user_id, lock, locked_by, status,
               joined_at, leave_effective_at)               -- lock: open | locked; status: invited | pending_approval | active | leaving
grants(id, circle_id, grantee_user_id, subject_kind, subject_id,
       permissions text[], perm_schema_version, is_guardianship, status,
       created_by, revoke_effective_at, created_at)         -- subject_kind: user | device | circle
                                                            -- status: proposed (grantee hasn't accepted) | active | revoking | revoked
                                                            -- is_guardianship: only set by guardianship flows; subject_kind must be user
grant_acceptances(grant_id, user_id, accepted_at)          -- per-subject consent (circle-wide grants: one row per member)
self_grant_reductions(user_id, circle_id, permissions text[], accepted_at NULL, created_at)  -- the self-grant itself is computed, not stored
incoming_caps(minor_user_id, permissions text[], join_approval, updated_by, version)  -- one row per minor
devices(id, user_id, name, platform, client_version, protocol_version,
        capabilities jsonb, last_seen_at, status, enrolled_by, created_at)
device_tokens(id, device_id, token_hash, created_at, revoked_at, last_used_at)
enrollment_codes(id, code_hash, for_user_id, issued_by, device_id NULL, expires_at, used_at)  -- device_id set = re-enrollment code

-- rules
categories(id, owner_kind, owner_id, name, version, preset_ref, created_by, ...)
matchers(id, category_id, platform, kind, pattern, version)   -- kind: app_id | exe | domain | title_regex | url_regex
rules(id, lineage_id, owner_kind, owner_id, subject_kind, subject_id, type,
      spec jsonb, schema_version, priority, enabled, author_id, created_at,
      effective_at, superseded_by)                          -- one row per revision; owner_kind: instance | circle | personal
exception_overrides(exception_lineage_id, overridable_lineage_id)   -- may_override, recomputed on directory/rule changes
ruleset_versions(user_id, version, computed_at)            -- per subject user; clients sync from it (DesiredState.version is client-local)

-- changes
change_requests(id, kind, action, payload jsonb, schema_version, owner_kind, owner_id,
                subjects uuid[], requested_by, direction, policy jsonb,
                status, requested_at, effective_at, decided_at)
change_votes(change_request_id, user_id, vote, at)         -- vote: approve | reject (veto reserved)

-- usage
events(id, device_id, user_id, ts_wall, ts_mono, duration, target jsonb,
       title, url, state, category_id, event_schema_version)  -- PARTITION BY RANGE (ts_wall)
rollups(user_id, device_id, category_id, period_start, period_kind, seconds, updated_at)
usage_counters(user_id, lineage, window_day, device_id, used_ms, spans bigint[], updated_at)  -- per-device G-counter with intervals (ADR 0042)
usage_resets(user_id, lineage, window_day, generation, reset_at)   -- dev mode
history_accounts(user_id, detail, titles, kept, shorten_at, version, epoch, updated_at)   -- ADR 0043
history_logs(no, user_id, log, device_id, joined_rev, after_rev, seen_at)                 -- what one installation recorded
history_stretches(log_no, id, start_ms, end_ms, offset_secs, kind, source, target, title, url, rev)   -- kind `away`: nobody there, the reason in target (ADR 0055)
history_apps(user_id, platform_id, name)
history_forgets(user_id, id, log, from_ms, to_ms, kind, target, titles_only, rev)         -- deletions some device hasn't heard of
leases(id, device_id, rule_lineage_id, window_start, granted_seconds, used_seconds, expires_at)
debt_ledger(id, user_id, rule_lineage_id, window_start, seconds, reason, source)   -- reason: overuse | bypass | offline
bypasses(id, user_id, device_id, started_at, ended_at, reason_text, scope, counted_as_debt)

-- push & audit
push_endpoints(id, device_id, kind, endpoint, created_at, revoked_at)
audit_log(id, at, actor_user_id, actor_device_id, action, object_kind, object_id, details jsonb)
settings(scope_kind, scope_id, key, value jsonb, version)
```

### Partitioning and retention
- `events` partitioned by month on `ts_wall`; retention drops whole partitions.
- `usage_counters` and `usage_resets` are deleted 16 days after the day their
  window started on.
- `history_stretches` older than the account's limit are deleted every hour; a
  limit made shorter takes effect a day later, the admin's a week later.
  `history_forgets` go once every device of the account has heard of them.
  Backups keep what was deleted until they expire: treat them as what they
  are, records of people's days.
- `rollups` kept much longer (default: forever, configurable).
- `audit_log` retention configurable, default 2 years.
- Retention per instance, overridable per user (never above instance max).
- Data of removed users: per admin policy (delete / archive / ask), see
  [auth.md](auth.md).

### Rollups
Budget checks never scan `events` ([ADR 0021](adr/0021-precomputed-rollups.md)).
Ingest updates `counters` and `rollups` transactionally. A rebuild job can
recompute rollups from events (e.g. after a category change applied
retroactively).

## 3. Retroactive categorisation

Since raw events are central, a category/matcher change can be applied to
history. Default: forward-only for budgets (no surprise blocks from a past
recategorisation); history views recompute. Option per instance:
`categories.retroactive_budgets = false`.

## 4. API surface (outline)

Spec lives in `proto/openapi.yaml`, written before code.

```
/                         the page: your devices, a code for a new one (ADR 0041)
/api/v1/auth/*            login, callback, logout, backchannel-logout
/api/v1/me                current user, circles, grants held and granted
/api/v1/users/*           admin user management
/api/v1/circles/*         circles, members, locks, invitations, settings
/api/v1/grants/*          propose, accept, change, revoke; incoming caps
/api/v1/users/{id}/effective-permissions   with sources
/api/v1/changes/*         change requests: list pending, approve, reject, veto, cancel
/api/v1/devices/*         list, enroll (token), rename, revoke, capabilities, health
/api/v1/device            the calling device (token check)
/api/v1/sync              a device's personal sync over HTTP, until /sync/v1
/api/v1/history           a device's timeline to the person's other devices, and theirs to it
/api/v1/categories/*      CRUD, presets, matchers
/api/v1/rules/*           CRUD (as change requests), explain, enforceability per device
/api/v1/usage/*           history, rollups, live status
/api/v1/bypasses/*        list, details
/api/v1/debt/*            ledger
/api/v1/audit/*           query
/api/v1/export, /import   rules/categories bundles (versioned format)
/api/v1/settings/*        instance/circle/user settings
/sync/v1                  WebSocket for clients (handshake + streams)
/healthz /readyz /metrics
```

`/api/v1/rules/{id}/explain?device=…` and `/api/v1/devices/{id}/explain?target=…`
answer "why is this blocked / allowed".

## 5. Configuration

- File (`clockblock.toml`, given by `--config` or `CLOCKBLOCK_CONFIG`) +
  `CLOCKBLOCK_*` env vars, which win, for deployment settings only. Unknown
  keys are refused. Built so far ([ADR 0037](adr/0037-server-stack.md)):

  | Key | Variable | Default |
  |---|---|---|
  | `listen` | `CLOCKBLOCK_LISTEN` | `127.0.0.1:8080` |
  | `public_url` | `CLOCKBLOCK_PUBLIC_URL` | none; `https://host[/path]` behind the proxy, gives devices their `sync_url` |
  | `trusted_proxies` | `CLOCKBLOCK_TRUSTED_PROXIES` | none; networks or addresses (comma-separated in the variable) whose `X-Forwarded-For` is believed. Set it behind a proxy: limits are per client address |
  | `dev_mode` | `CLOCKBLOCK_DEV_MODE` | `false`; `true` honours devices in dev mode: their changes apply at once ([ADR 0039](adr/0039-personal-sync.md)). Only to try clockblock out |
  | `database.url` | `CLOCKBLOCK_DATABASE_URL` | required; libpq URL or `key=value` pairs |
  | `database.max_connections` | `CLOCKBLOCK_DATABASE_MAX_CONNECTIONS` | 10 |
  | `history.max_detail` | `CLOCKBLOCK_HISTORY_MAX_DETAIL` | `forever`; the longest a user's timeline is kept: `off`, `90d`, `2y`, `forever` ([ADR 0043](adr/0043-history.md)). Shortening it deletes a week later |
  | `history.titles` | `CLOCKBLOCK_HISTORY_TITLES` | `true`; `false` takes no new window titles and page addresses |
  | `oidc.issuer` | `CLOCKBLOCK_OIDC_ISSUER` | none: no signing in. Exactly as the provider writes it; needs an `https://` `public_url` |
  | `oidc.client_id` | `CLOCKBLOCK_OIDC_CLIENT_ID` | required with an issuer |
  | `oidc.client_secret` | `CLOCKBLOCK_OIDC_CLIENT_SECRET` | none: a public client |
  | `oidc.client_secret_file` | `CLOCKBLOCK_OIDC_CLIENT_SECRET_FILE` | none; read at startup, instead of `client_secret` |
  | `oidc.scopes` | `CLOCKBLOCK_OIDC_SCOPES` | `profile`, on top of `openid` (space-separated in the variable) |
  | `oidc.admin_claim` | `CLOCKBLOCK_OIDC_ADMIN_CLAIM` | none; a claim, or a path to one (`realm_access.roles`) |
  | `oidc.admin_value` | `CLOCKBLOCK_OIDC_ADMIN_VALUE` | none; goes with `admin_claim` |
  | `oidc.name` | `CLOCKBLOCK_OIDC_NAME` | the issuer's host; for the sign-in button |
  | `oidc.ca_file` | `CLOCKBLOCK_OIDC_CA_FILE` | none; PEM authorities to trust instead of the public ones |
  | (logs) | `CLOCKBLOCK_LOG` | `info,tokio_postgres=warn` (tracing filter) |

  An empty `CLOCKBLOCK_OIDC_*` variable counts as not set. Coming with their
  slices: retention maxima, push relay URL.
- Everything user-facing (rules, defaults, circles) in the DB via UI/API.
- Optional git mode: a directory of rule bundles applied on startup/reload,
  see [rules.md](rules.md#9-ui-export-import-git-mode).

## 6. Operations

- Commands: `clockblock-server serve [--migrate]`, `migrate`, `schema`
  (state of the schema; exit status 1 unless current), `check` (settings,
  database, identity provider; prints the redirect address to register; exit
  status 1 if something is broken). `serve` logs the same findings.
- Operator commands ([ADR 0038](adr/0038-operator-bootstrap-and-token-hashing.md)),
  audited as `operator`: `user add <name>`, `user list`,
  `user disable <user>`, `user enable <user>`,
  `device code <user> [--ttl 15m]`, `device list [--user <user>]`,
  `device revoke <device>`, `audit [--limit 20]`. Users and devices are
  named by id, or by name when only one has it.
- Migrations: forward-only, versioned, run on startup (`serve --migrate`) or
  as a separate job (`migrate`, Helm hook). Without `--migrate`, `serve`
  refuses pending migrations. Every command refuses a database that a newer
  server migrated, or whose applied migrations differ from the binary's.
- Starting: `serve` waits up to 15 s for the database to take connections
  (they may start together), then exits with the cause; a wrong password or a
  missing database fails at once. Once running it reconnects by itself, and
  `/readyz` says `503` meanwhile.
- Probes: `/healthz` (process up, never touches the database), `/readyz`
  (database answers within 2 s and has this server's schema; `503` with a
  generic reason otherwise, details in the log).
- The identity provider is not part of readiness: when it is down, devices
  keep syncing and only signing in fails.
- Put a reverse proxy in front for TLS and HSTS. The server limits tries per
  client address, body sizes and request times itself
  ([ADR 0041](adr/0041-web-sign-in-and-hardening.md)).
- Outgoing connections: PostgreSQL, and the identity provider over HTTPS.
- Stops on SIGTERM or Ctrl-C after open requests finish.
- Container image ([ADR 0040](adr/0040-container-image.md)):
  `nix build .#server-image` (amd64; `.#server-image-arm64`), on Linux or
  macOS. It holds one static binary and nothing else: no shell, no root, no
  writable path. It listens on `0.0.0.0:8080` and runs `serve --migrate`;
  give it `CLOCKBLOCK_DATABASE_URL`, and behind a proxy
  `CLOCKBLOCK_PUBLIC_URL`, `CLOCKBLOCK_TRUSTED_PROXIES` and the
  `CLOCKBLOCK_OIDC_*` settings. Published as `ghcr.io/eyouga/clockblock-server:<version>` when a tag
  `server-v<version>` is pushed; deploy it by the digest the run prints.
  `scripts/push-server-image.sh <registry>/<owner>/clockblock-server` pushes a
  build of your own.
- Operator commands in the container go through the binary itself:
  `kubectl exec deploy/clockblock -- /bin/clockblock-server user list`.
- Metrics: request rates, sync sessions, ingest lag, rollup lag, devices not
  reporting, push failures.
- Horizontal scaling: not a goal for v1; single instance + Postgres. Keep
  WebSocket session state rebuildable to allow it later.
