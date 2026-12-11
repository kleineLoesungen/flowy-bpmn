-- Tags of processes (issue #60): a catalog like the elements, so the same tag
-- is not spelled three ways. The flow list filters by them.
CREATE TABLE tags (
    key        text        PRIMARY KEY CHECK (key ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    created_by text        NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE processes ADD COLUMN tags text[] NOT NULL DEFAULT '{}';
