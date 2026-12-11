-- Deleting ended instances (issue #66): admins and the owner role delete,
-- which hides the instance and keeps it restorable for a week; then it is
-- removed for good with its tasks, values and history.
ALTER TABLE instances ADD COLUMN deleted_at timestamptz, ADD COLUMN deleted_by text;
CREATE INDEX instances_deleted ON instances (deleted_at) WHERE deleted_at IS NOT NULL;

-- The event log stays append-only. The one exception: removing the events of
-- an instance that has been in the trash for a week, together with it.
CREATE OR REPLACE FUNCTION events_are_append_only() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' AND EXISTS (
        SELECT 1 FROM instances
        WHERE id = OLD.instance_id AND deleted_at < now() - interval '7 days'
    ) THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'events are append-only';
END;
$$;
