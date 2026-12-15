-- How long the latest version takes at most, in working days (ADR 22, issue
-- #82): {"days": n, "without": m}, NULL while no task has a duration. Call
-- tasks count with this value of the flow they start, as it was on deploy.
ALTER TABLE processes ADD COLUMN version_throughput jsonb;
