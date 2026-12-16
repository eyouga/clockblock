-- audit: append-only log of changes, later also of views
-- (docs/security-privacy.md). No foreign keys: entries outlive what they
-- name. Times come from the server's clock, not now().
CREATE TABLE audit_log (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at timestamptz NOT NULL,
    -- operator: someone running clockblock-server commands on the host.
    actor_kind text NOT NULL CHECK (actor_kind IN ('operator', 'user', 'device', 'system')),
    actor_user_id uuid,
    actor_device_id uuid,
    action text NOT NULL,
    object_kind text NOT NULL,
    object_id uuid,
    details jsonb NOT NULL DEFAULT '{}'
);

CREATE INDEX audit_log_at ON audit_log (at);
CREATE INDEX audit_log_object ON audit_log (object_kind, object_id);
