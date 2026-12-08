-- Element catalog (issue #18): tasks refer to an element by its stable key
-- (`flowy:element`), so processes stay consistent and can be filtered.
CREATE TABLE elements (
    key         text PRIMARY KEY CHECK (key ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
    name        text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    description text NOT NULL DEFAULT '' CHECK (char_length(description) <= 2000),
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text NOT NULL
);

-- What the draft and the latest version refer to, for filters. The Store fills
-- these on save and deploy, and once at start-up for rows from before
-- (usage_known = false), because SQL cannot read the BPMN.
ALTER TABLE processes
    ADD COLUMN draft_roles      text[] NOT NULL DEFAULT '{}',
    ADD COLUMN draft_elements   text[] NOT NULL DEFAULT '{}',
    ADD COLUMN version_roles    text[] NOT NULL DEFAULT '{}',
    ADD COLUMN version_elements text[] NOT NULL DEFAULT '{}',
    ADD COLUMN usage_known      boolean NOT NULL DEFAULT false;
