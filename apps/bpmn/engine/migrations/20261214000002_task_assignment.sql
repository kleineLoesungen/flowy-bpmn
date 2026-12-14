-- Role tasks can be assigned to one member of the role (issue #80); members
-- of the role may still complete them. History in `assigned` events.
ALTER TABLE tasks ADD COLUMN assigned_to text;
CREATE INDEX tasks_assigned_to ON tasks (assigned_to) WHERE completed_at IS NULL;

ALTER TABLE events DROP CONSTRAINT events_kind_check;
ALTER TABLE events ADD CONSTRAINT events_kind_check
    CHECK (kind IN ('started', 'task_opened', 'task_completed', 'completed', 'withdrawn',
                    'cancelled', 'call_started', 'call_ended', 'renamed', 'assigned'));
