-- Budgets per hour (ADR 0051): the hour a window starts at, on its day.
-- -1 for windows of a day or a week.

ALTER TABLE usage_counters
    ADD COLUMN window_hour smallint NOT NULL DEFAULT -1 CHECK (window_hour BETWEEN -1 AND 23),
    DROP CONSTRAINT usage_counters_pkey,
    ADD PRIMARY KEY (user_id, lineage, window_day, window_hour, device_id);

ALTER TABLE usage_resets
    ADD COLUMN window_hour smallint NOT NULL DEFAULT -1 CHECK (window_hour BETWEEN -1 AND 23),
    DROP CONSTRAINT usage_resets_pkey,
    ADD PRIMARY KEY (user_id, lineage, window_day, window_hour);
