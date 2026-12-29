-- When nobody was at a device, beside what was in front of it (ADR 0055):
-- the reason is in `target`.
ALTER TABLE history_stretches DROP CONSTRAINT history_stretches_kind_check;
ALTER TABLE history_stretches ADD CONSTRAINT history_stretches_kind_check
    CHECK (kind IN ('app', 'domain', 'away'));
-- To cut that time out for devices that don't know of it.
CREATE INDEX history_stretches_away ON history_stretches (log_no, end_ms)
    WHERE kind = 'away';
