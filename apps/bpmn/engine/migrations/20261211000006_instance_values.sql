-- The data pool of an instance (issue #39, ADR 15): the current value per
-- field key. Label and type are copied when the value is written, so the value
-- stays readable when the element's fields change later. Every change is also
-- in the event log, in the details of `task_completed`.
CREATE TABLE instance_values (
    instance_id uuid        NOT NULL REFERENCES instances (id),
    key         text        NOT NULL,
    label       text        NOT NULL,
    type        text        NOT NULL,
    value       jsonb       NOT NULL,
    task_id     uuid        NOT NULL REFERENCES tasks (id),
    changed_by  text        NOT NULL,
    changed_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (instance_id, key)
);
