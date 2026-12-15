-- Whether a person was in the admin group at their last browser sign-in.
-- A request with an API key is admin only with the scope "admin" and this flag (ADR 24).
ALTER TABLE users ADD COLUMN is_admin boolean NOT NULL DEFAULT false;
