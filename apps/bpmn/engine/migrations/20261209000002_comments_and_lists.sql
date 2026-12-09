-- Comments on completed tasks, and indexes for the instance list (issue #29).
ALTER TABLE tasks
    ADD COLUMN comment text CHECK (char_length(comment) <= 2000);

CREATE INDEX instances_by_process ON instances (process_id, version, created_at DESC);
CREATE INDEX instances_running ON instances (created_at DESC) WHERE completed_at IS NULL;
CREATE INDEX tasks_by_completer ON tasks (completed_by) WHERE completed_by IS NOT NULL;
