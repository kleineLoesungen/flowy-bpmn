-- Why the last attempt of an automatic task failed, also in English (issue
-- #78); `last_error` keeps the German wording. Older rows have only German.
ALTER TABLE tasks ADD COLUMN last_error_en text;
