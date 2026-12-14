-- Older versions of a flow are thinned out (issue #106): a version per day after
-- a week, per week after two weeks, a single one after four. Versions still
-- never change, and only the thinning may delete them: it sets
-- `store.thinning` for its own transaction.
CREATE OR REPLACE FUNCTION reject_version_change() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' AND current_setting('store.thinning', true) = 'on' THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'deployed versions are immutable';
END;
$$;
