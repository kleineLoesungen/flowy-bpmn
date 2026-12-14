-- Due dates and reminders (ADR 22, issue #82).

-- The day a task is due, counted in working days from the day it opened;
-- NULL without a duration. Reminded once, on the morning of that day.
ALTER TABLE tasks
    ADD COLUMN due_on date,
    ADD COLUMN reminded_at timestamptz;
CREATE INDEX tasks_to_remind ON tasks (due_on)
    WHERE completed_at IS NULL AND reminded_at IS NULL AND due_on IS NOT NULL;

-- Working days each call task of a version takes: the throughput of the flow
-- it starts, as the Store said when the version was first used here.
ALTER TABLE definitions ADD COLUMN call_days jsonb NOT NULL DEFAULT '{}';

ALTER TABLE events DROP CONSTRAINT events_kind_check;
ALTER TABLE events ADD CONSTRAINT events_kind_check
    CHECK (kind IN ('started', 'task_opened', 'task_completed', 'completed', 'withdrawn',
                    'cancelled', 'call_started', 'call_ended', 'renamed', 'assigned', 'reminded'));
