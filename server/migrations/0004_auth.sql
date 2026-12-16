-- auth: device tokens (docs/auth.md §3, ADR 0007). Random 256-bit, kept as
-- SHA-256 only (ADR 0038). A device has one live token; rotation adds the
-- next before revoking the last.
CREATE TABLE device_tokens (
    id uuid PRIMARY KEY,
    device_id uuid NOT NULL REFERENCES devices (id),
    token_hash bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL,
    last_used_at timestamptz,
    revoked_at timestamptz
);

CREATE INDEX device_tokens_device ON device_tokens (device_id);
