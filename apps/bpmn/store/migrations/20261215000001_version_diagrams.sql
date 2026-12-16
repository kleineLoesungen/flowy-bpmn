-- The diagram of a version as SVG, drawn by the editor right after deploying (ADR 25).
-- Versions stay immutable (ADR 4); the diagram lives beside them and goes with them.
CREATE TABLE version_diagrams (
    process_id uuid NOT NULL,
    number     integer NOT NULL,
    svg        text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by text NOT NULL,
    PRIMARY KEY (process_id, number),
    FOREIGN KEY (process_id, number) REFERENCES versions (process_id, number) ON DELETE CASCADE
);
