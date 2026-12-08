-- Supervisor per user and deputies for a period (ADR 10).

ALTER TABLE users
    ADD COLUMN supervisor_id text REFERENCES users (id),
    ADD CONSTRAINT users_not_own_supervisor CHECK (supervisor_id <> id);

CREATE INDEX users_by_supervisor ON users (supervisor_id);

-- While a period runs (starts_at <= now < ends_at), the deputy may complete
-- the tasks assigned to the user personally.
CREATE TABLE deputies (
    id         uuid PRIMARY KEY,
    user_id    text NOT NULL REFERENCES users (id),
    deputy_id  text NOT NULL REFERENCES users (id),
    starts_at  timestamptz NOT NULL,
    ends_at    timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (deputy_id <> user_id),
    CHECK (starts_at < ends_at)
);

CREATE INDEX deputies_by_user ON deputies (user_id, ends_at);
