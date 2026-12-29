-- Personal scopes (ADR 0039): each account's settings, categories and rules,
-- the changes made to them, and which devices sync them.

-- One row per account whose scope a device has uploaded. `version` grows
-- with every change to the items or to the waiting changes.
CREATE TABLE personal_scopes (
    user_id     uuid PRIMARY KEY REFERENCES users (id),
    version     bigint NOT NULL CHECK (version >= 0),
    imported_by uuid NOT NULL REFERENCES devices (id),
    created_at  timestamptz NOT NULL,
    updated_at  timestamptz NOT NULL
);

-- Applied items. `def` is the JSON definition (categories as copies).
CREATE TABLE scope_items (
    user_id  uuid NOT NULL REFERENCES personal_scopes (user_id),
    kind     text NOT NULL CHECK (kind IN ('settings', 'category', 'rule')),
    item_id  text NOT NULL,
    position bigint NOT NULL DEFAULT 0,
    def      jsonb NOT NULL,
    PRIMARY KEY (user_id, kind, item_id)
);

-- Stable per rule id, never reused: budget counters refer to it.
CREATE TABLE rule_lineages (
    user_id uuid NOT NULL REFERENCES users (id),
    rule_id text NOT NULL,
    lineage uuid NOT NULL UNIQUE,
    PRIMARY KEY (user_id, rule_id)
);

-- Every change to a personal scope, applied or not (rules.md §6). Devices
-- choose the id of their edits, so a retried sync never applies one twice.
CREATE TABLE change_requests (
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES users (id),
    device_id    uuid REFERENCES devices (id),
    origin       text NOT NULL CHECK (origin IN ('edit', 'import', 'merge')),
    kind         text NOT NULL CHECK (kind IN ('settings', 'category', 'rule')),
    item_id      text NOT NULL,
    old_def      jsonb,
    new_def      jsonb,
    position     bigint,
    direction    text NOT NULL CHECK (direction IN ('tighten', 'loosen', 'neutral')),
    summary      text NOT NULL,
    status       text NOT NULL
                 CHECK (status IN ('pending', 'applied', 'cancelled', 'superseded')),
    dev_mode     boolean NOT NULL DEFAULT false,
    requested_at timestamptz NOT NULL,
    effective_at timestamptz NOT NULL,
    decided_at   timestamptz
);

CREATE UNIQUE INDEX change_requests_one_waiting
    ON change_requests (user_id, kind, item_id) WHERE status = 'pending';
CREATE INDEX change_requests_by_user ON change_requests (user_id, requested_at);

-- Devices that joined their account's scope, and how.
CREATE TABLE sync_devices (
    device_id    uuid PRIMARY KEY REFERENCES devices (id),
    user_id      uuid NOT NULL REFERENCES users (id),
    joined_as    text NOT NULL CHECK (joined_as IN ('import', 'merge')),
    joined_at    timestamptz NOT NULL,
    last_sync_at timestamptz NOT NULL,
    last_version bigint NOT NULL
);
