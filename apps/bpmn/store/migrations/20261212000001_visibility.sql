-- Three levels of visibility (issue #73, ADR 14): public as before; locked
-- shows everyone only the title, and other flows may call it; secret is
-- what "locked" was: seen only by those involved, never called. Locked
-- processes so far become secret, so nothing changes for them.
ALTER TABLE processes
    ADD COLUMN visibility text NOT NULL DEFAULT 'public'
        CHECK (visibility IN ('public', 'locked', 'secret'));
UPDATE processes SET visibility = 'secret' WHERE locked;
ALTER TABLE processes DROP COLUMN locked;
