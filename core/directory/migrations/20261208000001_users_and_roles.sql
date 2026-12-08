-- Users (known from their first request), roles and memberships (ADR 8).
-- Tables live in the schema "directory", which the service sets as search_path.

CREATE TABLE users (
    id            text PRIMARY KEY,
    email         text,
    name          text,
    first_seen_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at  timestamptz NOT NULL DEFAULT now()
);

-- The key is stable (other services store it, e.g. in BPMN lanes); the name can change.
-- "everyone" is built in and therefore never stored.
CREATE TABLE roles (
    key        text PRIMARY KEY CHECK (key ~ '^[a-z0-9][a-z0-9-]{0,62}$' AND key <> 'everyone'),
    name       text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by text NOT NULL
);

CREATE TABLE memberships (
    user_id    text NOT NULL REFERENCES users (id),
    role_key   text NOT NULL REFERENCES roles (key),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by text NOT NULL,
    PRIMARY KEY (user_id, role_key)
);

CREATE INDEX memberships_by_role ON memberships (role_key);
