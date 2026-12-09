-- Engine v1 (ADR 12): instances of deployed versions, their open tasks and
-- waiting joins, and an append-only event log per instance.

-- Copies of the deployed versions that instances run on; versions are immutable.
CREATE TABLE definitions (
    process_id uuid    NOT NULL,
    version    integer NOT NULL,
    name       text    NOT NULL,
    owner_role text,
    xml        text    NOT NULL,
    fetched_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (process_id, version)
);

CREATE TABLE instances (
    id              uuid PRIMARY KEY,
    process_id      uuid    NOT NULL,
    version         integer NOT NULL,
    created_by      text    NOT NULL,
    created_by_name text,
    created_at      timestamptz NOT NULL DEFAULT now(),
    completed_at    timestamptz,
    FOREIGN KEY (process_id, version) REFERENCES definitions (process_id, version)
);

CREATE INDEX instances_by_creator ON instances (created_by, created_at DESC);

-- A task is open to the members of a role or assigned to one person (ADR 10).
CREATE TABLE tasks (
    id           uuid PRIMARY KEY,
    instance_id  uuid NOT NULL REFERENCES instances (id),
    node_id      text NOT NULL,
    name         text NOT NULL,
    element      text,
    role         text,
    assignee     text,
    opened_at    timestamptz NOT NULL DEFAULT now(),
    completed_at timestamptz,
    completed_by text,
    CHECK ((role IS NULL) <> (assignee IS NULL)),
    CHECK ((completed_at IS NULL) = (completed_by IS NULL))
);

CREATE INDEX tasks_by_instance ON tasks (instance_id, opened_at);
CREATE INDEX open_tasks_by_role ON tasks (role) WHERE completed_at IS NULL;
CREATE INDEX open_tasks_by_assignee ON tasks (assignee) WHERE completed_at IS NULL;

-- Tokens that arrived at a parallel join and wait for the others.
CREATE TABLE waiting_tokens (
    instance_id uuid    NOT NULL REFERENCES instances (id),
    gateway_id  text    NOT NULL,
    tokens      integer NOT NULL CHECK (tokens > 0),
    PRIMARY KEY (instance_id, gateway_id)
);

CREATE TABLE events (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    instance_id uuid NOT NULL REFERENCES instances (id),
    at          timestamptz NOT NULL DEFAULT now(),
    actor       text NOT NULL,
    kind        text NOT NULL CHECK (kind IN ('started', 'task_opened', 'task_completed', 'completed')),
    task_id     uuid,
    node_id     text,
    details     jsonb NOT NULL DEFAULT '{}'
);

CREATE INDEX events_by_instance ON events (instance_id, id);

CREATE FUNCTION events_are_append_only() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'events are append-only';
END;
$$;

CREATE TRIGGER events_append_only
    BEFORE UPDATE OR DELETE ON events
    FOR EACH ROW EXECUTE FUNCTION events_are_append_only();
