-- Flows that are only documented and never started (issue #153); their BPMN
-- says so with isExecutable="false".
ALTER TABLE processes ADD COLUMN documentation_only boolean NOT NULL DEFAULT false;
