-- Every process belongs to a role (ADR 8, issue #17). Members of that role and
-- admins may change it. Processes created before roles existed have no owner;
-- only admins may change them until an owner is set.
ALTER TABLE processes
    ADD COLUMN owner_role  text CHECK (owner_role <> 'everyone'),
    ADD COLUMN archived_at timestamptz,
    ADD COLUMN archived_by text;

CREATE INDEX processes_by_owner ON processes (owner_role);
