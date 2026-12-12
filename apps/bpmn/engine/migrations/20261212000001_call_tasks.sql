-- Call tasks (ADR 19): a person of the lane starts another flow; the task
-- stays open until that instance ends, then the worker completes it.
ALTER TABLE tasks DROP CONSTRAINT tasks_action_check;
ALTER TABLE tasks DROP CONSTRAINT tasks_performer;
ALTER TABLE tasks
    ADD CONSTRAINT tasks_action_check CHECK (action IN ('webhook', 'mail', 'document', 'call')),
    -- Call tasks belong to people like other tasks; automatic ones to nobody.
    ADD CONSTRAINT tasks_performer CHECK (
        CASE WHEN action IS NULL OR action = 'call' THEN (role IS NULL) <> (assignee IS NULL)
             ELSE role IS NULL AND assignee IS NULL END
    ),
    -- The instance the call task started; it waits for it.
    ADD COLUMN child_instance_id uuid REFERENCES instances (id) ON DELETE SET NULL;
CREATE INDEX tasks_by_child ON tasks (child_instance_id) WHERE child_instance_id IS NOT NULL;

-- Started by a call task of that instance.
ALTER TABLE instances
    ADD COLUMN parent_instance_id uuid REFERENCES instances (id) ON DELETE SET NULL;
CREATE INDEX instances_by_parent ON instances (parent_instance_id) WHERE parent_instance_id IS NOT NULL;

-- Values and documents handed over from the calling instance belong to no task.
ALTER TABLE instance_values ALTER COLUMN task_id DROP NOT NULL;
ALTER TABLE documents ALTER COLUMN task_id DROP NOT NULL;
ALTER TABLE documents
    ADD COLUMN from_instance_id uuid REFERENCES instances (id) ON DELETE SET NULL;

-- A call task started an instance, or that instance ended without finishing.
ALTER TABLE events DROP CONSTRAINT events_kind_check;
ALTER TABLE events ADD CONSTRAINT events_kind_check
    CHECK (kind IN ('started', 'task_opened', 'task_completed', 'completed', 'withdrawn',
                    'cancelled', 'call_started', 'call_ended'));
