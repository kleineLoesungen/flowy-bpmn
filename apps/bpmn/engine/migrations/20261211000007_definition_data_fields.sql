-- The definitions of the data fields a version uses, copied with the version
-- from the Store (ADR 16): labels, types and options never change while an
-- instance runs.
ALTER TABLE definitions ADD COLUMN data_fields jsonb NOT NULL DEFAULT '[]';
