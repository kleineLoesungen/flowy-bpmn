-- A short description of a flow (issue #83): a few sentences, shown in the
-- list and before starting.
ALTER TABLE processes
    ADD COLUMN description text NOT NULL DEFAULT ''
        CHECK (char_length(description) <= 300);
