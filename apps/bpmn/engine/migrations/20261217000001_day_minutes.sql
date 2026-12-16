-- How long a working day was when a version was deployed (issue #151):
-- durations in hours turn into days with it. Versions from before had 8 hours.
ALTER TABLE definitions ADD COLUMN day_minutes integer NOT NULL DEFAULT 480 CHECK (day_minutes > 0);
