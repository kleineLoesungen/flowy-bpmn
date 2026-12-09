-- Tasks in the lane of "everyone" (or outside lanes) belong to the person who
-- started the instance (ADR 12): open ones move from the role to that person.
UPDATE tasks t
SET role = NULL, assignee = i.created_by
FROM instances i
WHERE t.instance_id = i.id
  AND t.completed_at IS NULL
  AND t.role = 'everyone';
