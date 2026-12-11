-- Fields of catalog elements (issue #39, ADR 15): what a task of the element
-- asks for when it is completed. The Store checks them; the engine reads them
-- when a task is completed, so changes apply to running instances too.
ALTER TABLE elements ADD COLUMN fields jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(fields) = 'array');
