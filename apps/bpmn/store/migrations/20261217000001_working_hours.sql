-- The organisation's working hours (issue #151), set by admins: one row,
-- minutes after midnight of TIME_ZONE, Monday to Friday.
CREATE TABLE working_hours (
    single boolean PRIMARY KEY DEFAULT true CHECK (single),
    start_minute integer NOT NULL CHECK (start_minute BETWEEN 0 AND 1439),
    end_minute integer NOT NULL CHECK (end_minute BETWEEN 1 AND 1440),
    updated_at timestamptz,
    updated_by text,
    CHECK (end_minute - start_minute >= 60)
);
INSERT INTO working_hours (start_minute, end_minute) VALUES (8 * 60, 16 * 60);

-- How long a working day was when a version was deployed: its durations in
-- hours and its throughput keep that length.
ALTER TABLE versions ADD COLUMN day_minutes integer NOT NULL DEFAULT 480 CHECK (day_minutes > 0);
