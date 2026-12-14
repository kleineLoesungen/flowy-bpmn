-- Every flow gets a readable key, formed from its name once and never
-- changed (issue #98, ADR 21). It is the id of the BPMN process and what call
-- tasks name in `calledElement`. The store fills it for existing flows when it
-- starts, because keys are formed in Rust (`process_key`).
ALTER TABLE processes ADD COLUMN key text;
CREATE UNIQUE INDEX processes_key ON processes (key);
