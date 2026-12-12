-- Deleted roles stay a week in the trash (issue #69, like ADR 17). Meanwhile
-- they grant nothing and cannot be assigned; afterwards they go for good,
-- with their memberships.
ALTER TABLE roles
    ADD COLUMN deleted_at timestamptz,
    ADD COLUMN deleted_by text;
CREATE INDEX deleted_roles ON roles (deleted_at) WHERE deleted_at IS NOT NULL;
