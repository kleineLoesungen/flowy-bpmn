-- Exports are written in a language now (issue #78). Targets made before were
-- German; saying so keeps unchanged settings from looking new, which would
-- start over in a new database.
UPDATE targets
SET settings = settings || '{"language": "de"}'::jsonb
WHERE kind = 'notion' AND NOT settings ? 'language';
