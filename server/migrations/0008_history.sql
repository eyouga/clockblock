-- History (ADR 0043): which app or site was in front on each device, and
-- when. Only accounts whose user said yes have any.

CREATE TABLE history_accounts (
    user_id    uuid PRIMARY KEY REFERENCES users (id),
    -- What the user chose: `off`, `90d`, `2y`, `forever` (model/history.rs).
    detail     text NOT NULL,
    titles     boolean NOT NULL,
    -- What deleting goes by: a shorter limit takes over at `shorten_at`.
    kept       text NOT NULL,
    shorten_at timestamptz,
    -- Counts changes; rows carry the one that wrote them.
    version    bigint NOT NULL DEFAULT 0,
    -- Another value: devices send again what they have.
    epoch      uuid NOT NULL,
    updated_at timestamptz NOT NULL
);

-- What one installation recorded. It keeps its id when it enrolls again.
CREATE TABLE history_logs (
    no         integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users (id),
    log        uuid NOT NULL,
    -- The device it came from last.
    device_id  uuid NOT NULL REFERENCES devices (id),
    -- The account's version when it joined: what was deleted before doesn't
    -- concern it.
    joined_rev bigint NOT NULL,
    -- What the device said it has.
    after_rev  bigint NOT NULL,
    seen_at    timestamptz NOT NULL,
    UNIQUE (user_id, log)
);

CREATE TABLE history_stretches (
    log_no      integer NOT NULL REFERENCES history_logs (no),
    -- Chosen by the device. Deleting the middle leaves two with one id.
    id          bigint NOT NULL,
    start_ms    bigint NOT NULL,
    end_ms      bigint NOT NULL,
    offset_secs integer NOT NULL,
    kind        text NOT NULL CHECK (kind IN ('app', 'domain')),
    source      text NOT NULL,
    target      text NOT NULL,
    title       text,
    url         text,
    rev         bigint NOT NULL,
    PRIMARY KEY (log_no, id, start_ms),
    CHECK (start_ms < end_ms)
);

CREATE INDEX history_stretches_rev ON history_stretches (log_no, rev);
CREATE INDEX history_stretches_end ON history_stretches (log_no, end_ms);

-- What devices call their apps, for those that don't have them.
CREATE TABLE history_apps (
    user_id     uuid NOT NULL REFERENCES users (id),
    platform_id text NOT NULL,
    name        text NOT NULL,
    PRIMARY KEY (user_id, platform_id)
);

-- What was deleted, until every device has heard: one that was offline must
-- not bring it back.
CREATE TABLE history_forgets (
    user_id     uuid NOT NULL REFERENCES users (id),
    id          uuid NOT NULL,
    -- NULL: every device's.
    log         uuid,
    from_ms     bigint NOT NULL,
    to_ms       bigint NOT NULL,
    -- NULL: every app and site.
    kind        text CHECK (kind IN ('app', 'domain')),
    target      text,
    titles_only boolean NOT NULL,
    rev         bigint NOT NULL,
    PRIMARY KEY (user_id, id),
    CHECK ((kind IS NULL) = (target IS NULL))
);
