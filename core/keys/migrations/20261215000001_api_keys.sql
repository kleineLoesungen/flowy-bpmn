-- API keys (ADR 24). Tables live in the schema "keys", which the service sets as search_path.
-- Only the SHA-256 hash of a key is stored; "prefix" is its start, for recognising it.
-- Owner name and e-mail are those of the key's creation; rights come from the directory.

CREATE TABLE api_keys (
    id           uuid PRIMARY KEY,
    hash         bytea NOT NULL UNIQUE,
    prefix       text NOT NULL,
    name         text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    scopes       text[] NOT NULL CHECK ('read' = ANY (scopes)),
    owner_id     text NOT NULL,
    owner_email  text,
    owner_name   text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    -- Valid through this day; NULL means no expiry.
    expires_on   date,
    last_used_at timestamptz
);

CREATE INDEX api_keys_by_owner ON api_keys (owner_id);
