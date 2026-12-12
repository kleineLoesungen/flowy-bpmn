-- Credentials for webhooks (ADR 18): a header value or an HMAC secret. Admins
-- set them; the value is never returned by the public API, only to the
-- engine on /internal. Flows refer to them by key.
CREATE TABLE credentials (
    key        text        PRIMARY KEY CHECK (key ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    value      text        NOT NULL CHECK (char_length(value) BETWEEN 1 AND 4096),
    created_by text        NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
