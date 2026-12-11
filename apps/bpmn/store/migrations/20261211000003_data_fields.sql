-- Data fields become a catalog of their own (ADR 16). Tasks use them in the
-- process with flowy:data, so the fields of elements (ADR 15) move here: one
-- field per key, the first definition wins. Whether a field is required now
-- belongs to the task in the process.
CREATE TABLE data_fields (
    key        text        PRIMARY KEY CHECK (key ~ '^[a-z][a-z0-9-]{0,39}$'),
    label      text        NOT NULL,
    type       text        NOT NULL,
    options    jsonb       NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(options) = 'array'),
    created_by text        NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

INSERT INTO data_fields (key, label, type, options, created_by, created_at)
SELECT DISTINCT ON (field ->> 'key')
       field ->> 'key', field ->> 'label', field ->> 'type',
       coalesce(field -> 'options', '[]'::jsonb), e.created_by, e.created_at
FROM elements e, jsonb_array_elements(e.fields) AS field
WHERE field ->> 'key' ~ '^[a-z][a-z0-9-]{0,39}$'
ORDER BY field ->> 'key', e.created_at;

ALTER TABLE elements DROP COLUMN fields;

-- A version keeps the definitions of the fields it uses, as they were when it
-- was deployed (ADR 4): the engine reads them from there.
ALTER TABLE versions ADD COLUMN data_fields jsonb NOT NULL DEFAULT '[]';

-- Which processes use a field, like roles and elements; filled from the XML.
ALTER TABLE processes
    ADD COLUMN draft_data_fields   text[] NOT NULL DEFAULT '{}',
    ADD COLUMN version_data_fields text[] NOT NULL DEFAULT '{}';
UPDATE processes SET usage_known = false;
