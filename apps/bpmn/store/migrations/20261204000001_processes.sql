-- Processes with their current draft, and the immutable versions deployed from it (ADR 4).
-- Tables live in the schema "store", which the service sets as search_path.

CREATE TABLE processes (
    id               uuid PRIMARY KEY,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       text NOT NULL,
    draft_xml        text,
    draft_updated_at timestamptz,
    draft_updated_by text
);

CREATE TABLE versions (
    process_id uuid NOT NULL REFERENCES processes (id),
    number     integer NOT NULL CHECK (number > 0),
    xml        text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by text NOT NULL,
    PRIMARY KEY (process_id, number)
);

-- Versions are never changed once deployed.
CREATE FUNCTION reject_version_change() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'deployed versions are immutable';
END;
$$;

CREATE TRIGGER versions_are_immutable
    BEFORE UPDATE OR DELETE ON versions
    FOR EACH ROW EXECUTE FUNCTION reject_version_change();
