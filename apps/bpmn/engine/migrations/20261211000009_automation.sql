-- Automatic tasks (ADR 18): a webhook, a mail or a document, run by the
-- engine's worker. They have neither a role nor an assignee.
ALTER TABLE tasks DROP CONSTRAINT tasks_check;
ALTER TABLE tasks
    ADD COLUMN action          text CHECK (action IN ('webhook', 'mail', 'document')),
    ADD COLUMN attempts        integer NOT NULL DEFAULT 0,
    ADD COLUMN next_attempt_at timestamptz,
    ADD COLUMN last_error      text,
    ADD CONSTRAINT tasks_performer CHECK (
        CASE WHEN action IS NULL THEN (role IS NULL) <> (assignee IS NULL)
             ELSE role IS NULL AND assignee IS NULL END
    );
CREATE INDEX due_automatic_tasks ON tasks (next_attempt_at)
    WHERE action IS NOT NULL AND completed_at IS NULL;

-- Documents written by document tasks: text with a file name, downloadable
-- from the instance and usable as mail attachment or webhook body.
CREATE TABLE documents (
    id           uuid        PRIMARY KEY,
    instance_id  uuid        NOT NULL REFERENCES instances (id),
    task_id      uuid        NOT NULL REFERENCES tasks (id),
    node_id      text        NOT NULL,
    name         text        NOT NULL,
    media_type   text        NOT NULL,
    content      text        NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX documents_by_instance ON documents (instance_id, created_at);
