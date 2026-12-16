-- Role of the start lane of the latest version (issue #143): who may start
-- it, `everyone` when anyone may; NULL before the first deploy. The editor
-- offers the start only to its members, the engine still checks it.
ALTER TABLE processes ADD COLUMN version_start_role text;
