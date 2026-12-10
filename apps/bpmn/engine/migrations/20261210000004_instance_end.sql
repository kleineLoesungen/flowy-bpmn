-- Instances can end early (issue #41): withdrawn by whoever started them, or
-- cancelled by an admin or a member of the process's owner role. Open tasks
-- and waiting joins are removed then; the event log keeps what happened.
ALTER TABLE instances ADD COLUMN end_reason text CHECK (end_reason IN ('completed', 'withdrawn', 'cancelled'));
UPDATE instances SET end_reason = 'completed' WHERE completed_at IS NOT NULL;
ALTER TABLE instances ADD CONSTRAINT instances_end_reason_when_ended CHECK ((completed_at IS NULL) = (end_reason IS NULL));

ALTER TABLE events DROP CONSTRAINT events_kind_check;
ALTER TABLE events ADD CONSTRAINT events_kind_check
    CHECK (kind IN ('started', 'task_opened', 'task_completed', 'completed', 'withdrawn', 'cancelled'));
