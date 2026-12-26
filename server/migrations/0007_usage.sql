-- Combined budgets (ADR 0042): the time each device counted toward each
-- budget window. Kept for 16 days (budgets.rs).

CREATE TABLE usage_counters (
    user_id    uuid NOT NULL REFERENCES users (id),
    -- The budget (rule_lineages.lineage).
    lineage    uuid NOT NULL,
    -- The local day the window starts on, as days since 1970-01-01.
    window_day integer NOT NULL,
    device_id  uuid NOT NULL REFERENCES devices (id),
    used_ms    bigint NOT NULL CHECK (used_ms >= 0),
    -- When it was counted, in Unix ms: start, end, start, end…
    spans      bigint[] NOT NULL CHECK (cardinality(spans) % 2 = 0),
    updated_at timestamptz NOT NULL,
    PRIMARY KEY (user_id, lineage, window_day, device_id)
);

-- Windows put back to zero in dev mode: counts of an earlier generation are
-- dropped, also those a device sends late.
CREATE TABLE usage_resets (
    user_id    uuid NOT NULL REFERENCES users (id),
    lineage    uuid NOT NULL,
    window_day integer NOT NULL,
    generation bigint NOT NULL CHECK (generation > 0),
    reset_at   timestamptz NOT NULL,
    PRIMARY KEY (user_id, lineage, window_day)
);
