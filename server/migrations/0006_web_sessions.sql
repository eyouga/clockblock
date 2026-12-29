-- auth: people signed in on the web (docs/auth.md §5, ADR 0041). The cookie
-- holds 256 random bits, kept as SHA-256 only. A row is deleted when its
-- session ends; the audit log remembers that it existed.
CREATE TABLE web_sessions (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users (id),
    token_hash bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL,
    last_seen_at timestamptz NOT NULL,
    -- However much it is used.
    expires_at timestamptz NOT NULL
);

CREATE INDEX web_sessions_user ON web_sessions (user_id);
