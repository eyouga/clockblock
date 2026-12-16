-- directory: people, their devices, and the codes that enroll a device
-- (docs/server.md §2, docs/auth.md §3). `managed` is never stored: it is
-- derived from guardianship grants (ADR 0027), which come later.

-- oidc_* are NULL for accounts without an identity-provider login yet:
-- child profiles, and accounts an operator created. A link code adds one.
CREATE TABLE users (
    id uuid PRIMARY KEY,
    oidc_issuer text,
    oidc_sub text,
    display_name text NOT NULL CHECK (length(display_name) BETWEEN 1 AND 100),
    is_admin_cached boolean NOT NULL DEFAULT false,
    is_minor boolean NOT NULL DEFAULT false,
    birthdate date,
    -- IANA name; NULL: each device's own.
    timezone text,
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended', 'disabled')),
    created_by uuid REFERENCES users (id),
    created_at timestamptz NOT NULL,
    disabled_at timestamptz,
    UNIQUE (oidc_issuer, oidc_sub),
    CHECK ((oidc_issuer IS NULL) = (oidc_sub IS NULL))
);

CREATE TABLE devices (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users (id),
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    platform text NOT NULL CHECK (platform IN ('macos', 'linux', 'windows', 'android', 'ios')),
    client_version text,
    protocol_version text,
    capabilities jsonb NOT NULL DEFAULT '{}',
    status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'revoked')),
    -- NULL: enrolled with a code an operator issued.
    enrolled_by uuid REFERENCES users (id),
    created_at timestamptz NOT NULL,
    last_seen_at timestamptz,
    revoked_at timestamptz
);

CREATE INDEX devices_user ON devices (user_id);

-- Short, single-use. Only the hash is kept.
CREATE TABLE enrollment_codes (
    id uuid PRIMARY KEY,
    code_hash bytea NOT NULL UNIQUE,
    for_user_id uuid NOT NULL REFERENCES users (id),
    -- NULL: issued by an operator.
    issued_by uuid REFERENCES users (id),
    -- Set: re-enrolls that device (later).
    device_id uuid REFERENCES devices (id),
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    used_at timestamptz,
    used_by_device uuid REFERENCES devices (id)
);
