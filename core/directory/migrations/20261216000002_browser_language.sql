-- The language the person's browser prefers among those flowy speaks, from
-- `Accept-Language` at the last browser sign-in (issue #78). Without a pick
-- of their own, texts made on the server follow it, as the interface does.
ALTER TABLE users ADD COLUMN browser_language text CHECK (browser_language IN ('de', 'en'));
