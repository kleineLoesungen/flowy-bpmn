-- Locked processes (ADR 14): visible only to the owner role, admins, the roles
-- of their lanes and whoever takes part through instances.
ALTER TABLE processes ADD COLUMN locked boolean NOT NULL DEFAULT false;
