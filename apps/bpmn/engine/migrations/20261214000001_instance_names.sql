-- Instances have a name (issue #83): by default "<flow> - <creator> <start date>",
-- chosen at the start or changed later by the creator, the owner role or admins.
ALTER TABLE instances ADD COLUMN name text;
UPDATE instances i
    SET name = d.name || ' - ' || coalesce(i.created_by_name, i.created_by) || ' '
        || to_char(i.created_at AT TIME ZONE 'UTC', 'DD.MM.YYYY')
    FROM definitions d
    WHERE d.process_id = i.process_id AND d.version = i.version;
ALTER TABLE instances
    ALTER COLUMN name SET NOT NULL,
    ADD CONSTRAINT instances_name_length CHECK (char_length(name) BETWEEN 1 AND 300);

ALTER TABLE events DROP CONSTRAINT events_kind_check;
ALTER TABLE events ADD CONSTRAINT events_kind_check
    CHECK (kind IN ('started', 'task_opened', 'task_completed', 'completed', 'withdrawn',
                    'cancelled', 'call_started', 'call_ended', 'renamed'));
