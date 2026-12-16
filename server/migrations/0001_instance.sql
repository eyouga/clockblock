-- ops: this server's identity, created once. The sync handshake will send
-- it to clients so they can tell a reinstalled server from the one they
-- enrolled with.
CREATE TABLE instance (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    singleton boolean NOT NULL DEFAULT true UNIQUE CHECK (singleton),
    created_at timestamptz NOT NULL DEFAULT now()
);

INSERT INTO instance DEFAULT VALUES;
