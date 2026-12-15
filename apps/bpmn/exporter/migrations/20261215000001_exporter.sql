-- Export targets and what each of them holds (ADR 25). Tables live in the
-- schema "exporter", which the service sets as search_path.

CREATE TABLE targets (
    id          uuid PRIMARY KEY,
    kind        text NOT NULL CHECK (kind IN ('notion')),
    name        text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    enabled     boolean NOT NULL DEFAULT true,
    -- What an admin set, e.g. the credential key and the Notion page; never a secret.
    settings    jsonb NOT NULL,
    -- What the target created, e.g. the Notion database and data source.
    state       jsonb NOT NULL DEFAULT '{}',
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text NOT NULL,
    -- An admin asked to export everything again (ADR 25).
    refresh     boolean NOT NULL DEFAULT false,
    last_run_at timestamptz,
    -- Why the target as a whole failed at its last round, e.g. a wrong token.
    last_error  text
);

-- One row per flow a target holds or should hold.
CREATE TABLE exported (
    target_id   uuid NOT NULL REFERENCES targets (id) ON DELETE CASCADE,
    process_id  uuid NOT NULL,
    -- Where the flow lives in the target, e.g. the Notion page id.
    remote_id   text,
    -- The Store's revision and how much was shown ("full" or "name") at the last export.
    revision    text,
    shown       text,
    exported_at timestamptz,
    error       text,
    PRIMARY KEY (target_id, process_id)
);
