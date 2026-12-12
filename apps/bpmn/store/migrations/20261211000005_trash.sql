-- Deleting catalog entries (issue #66): admins delete, which hides the entry
-- and keeps it restorable for a week. An entry still used by a flow stays
-- hidden until no flow uses it any more; then it is removed for good.
ALTER TABLE elements    ADD COLUMN deleted_at timestamptz, ADD COLUMN deleted_by text;
ALTER TABLE data_fields ADD COLUMN deleted_at timestamptz, ADD COLUMN deleted_by text;
ALTER TABLE tags        ADD COLUMN deleted_at timestamptz, ADD COLUMN deleted_by text;
