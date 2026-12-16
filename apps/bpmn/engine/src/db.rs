//! Database access of the engine (`engine` schema, ADR 4, ADR 12).

use crate::words::Texts;
use std::collections::HashMap;

use sqlx::{FromRow, PgConnection, PgPool};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::flow::Joins;
use crate::services::Deployment;
use flowy_bpmn_model::fields::DataField;

#[derive(Debug, Clone, FromRow)]
pub struct InstanceRow {
    pub id: Uuid,
    /// Chosen or "<flow> - <creator> <start date>" (issue #83).
    pub name: String,
    pub process_id: Uuid,
    pub version: i32,
    pub process_name: String,
    pub owner_role: Option<String>,
    pub created_by: String,
    pub created_by_name: Option<String>,
    pub created_at: OffsetDateTime,
    /// When it ended, however (see `end_reason`).
    pub completed_at: Option<OffsetDateTime>,
    /// `completed`, `withdrawn` or `cancelled` once it ended.
    pub end_reason: Option<String>,
    /// In the trash since then (issue #66); removed for good a week later.
    pub deleted_at: Option<OffsetDateTime>,
    pub deleted_by: Option<String>,
    /// Started by a call task of that instance (ADR 19).
    pub parent_instance_id: Option<Uuid>,
}

const INSTANCE_COLUMNS: &str = "i.id, i.name, i.process_id, i.version, d.name AS process_name,
    d.owner_role, i.created_by, i.created_by_name, i.created_at, i.completed_at, i.end_reason,
    i.deleted_at, i.deleted_by, i.parent_instance_id";

/// A task with what the task list shows about its instance.
#[derive(Debug, Clone, FromRow)]
pub struct TaskRow {
    pub id: Uuid,
    pub instance_id: Uuid,
    pub node_id: String,
    pub name: String,
    pub element: Option<String>,
    pub role: Option<String>,
    pub assignee: Option<String>,
    pub opened_at: OffsetDateTime,
    pub completed_at: Option<OffsetDateTime>,
    pub completed_by: Option<String>,
    pub comment: Option<String>,
    /// Automatic tasks only (ADR 18): what they do, how often they ran, the last error.
    pub action: Option<String>,
    pub attempts: i32,
    pub last_error: Option<String>,
    /// The same in English (issue #78); `None` for attempts from before.
    pub last_error_en: Option<String>,
    /// Call tasks (ADR 19): the instance started, which the task waits for.
    pub child_instance_id: Option<Uuid>,
    /// A role task's member who takes care of it (issue #80).
    pub assigned_to: Option<String>,
    /// The day it is due, from its duration (ADR 22).
    pub due_on: Option<Date>,
    pub process_id: Uuid,
    pub version: i32,
    pub process_name: String,
    pub instance_created_by: String,
    pub instance_created_by_name: Option<String>,
    pub instance_created_at: OffsetDateTime,
}

const TASK_COLUMNS: &str = "t.id, t.instance_id, t.node_id, t.name, t.element, t.role,
    t.assignee, t.opened_at, t.completed_at, t.completed_by, t.comment, t.action, t.attempts,
    t.last_error, t.last_error_en, t.child_instance_id, t.assigned_to, t.due_on, i.process_id, i.version,
    d.name AS process_name, i.created_by AS instance_created_by,
    i.created_by_name AS instance_created_by_name, i.created_at AS instance_created_at";

const TASK_JOINS: &str = "tasks t
    JOIN instances i ON i.id = t.instance_id
    JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version";

#[derive(Debug, FromRow)]
pub struct EventRow {
    pub at: OffsetDateTime,
    pub actor: String,
    pub kind: String,
    pub task_id: Option<Uuid>,
    pub node_id: Option<String>,
    pub details: String,
}

/// A task to open; exactly one of `role` and `assignee` is set, or neither
/// for an automatic task, which has an `action` (ADR 18).
pub struct NewTask<'a> {
    pub node_id: &'a str,
    pub name: &'a str,
    pub element: Option<&'a str>,
    pub action: Option<&'a str>,
    pub role: Option<&'a str>,
    pub assignee: Option<&'a str>,
    /// From the task's duration in working days (ADR 22).
    pub due_on: Option<Date>,
}

/// Keeps a copy of a deployed version; versions never change, so a copy is final.
pub async fn store_definition(
    connection: &mut PgConnection,
    deployment: &Deployment,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO definitions
             (process_id, version, name, owner_role, xml, data_fields, call_days, day_minutes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (process_id, version) DO NOTHING",
    )
    .bind(deployment.process_id)
    .bind(deployment.version)
    .bind(&deployment.name)
    .bind(&deployment.owner_role)
    .bind(&deployment.xml)
    .bind(sqlx::types::Json(&deployment.data_fields))
    .bind(sqlx::types::Json(&deployment.call_days))
    .bind(deployment.day_minutes)
    .execute(connection)
    .await?;
    Ok(())
}

/// The BPMN of a version an instance runs on.
pub async fn definition_xml(
    pool: &PgPool,
    process_id: Uuid,
    version: i32,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT xml FROM definitions WHERE process_id = $1 AND version = $2")
        .bind(process_id)
        .bind(version)
        .fetch_optional(pool)
        .await
}

/// The data field definitions of a version (ADR 16).
pub async fn definition_data_fields(
    pool: &PgPool,
    process_id: Uuid,
    version: i32,
) -> Result<Vec<DataField>, sqlx::Error> {
    let fields: Option<sqlx::types::Json<Vec<DataField>>> = sqlx::query_scalar(
        "SELECT data_fields FROM definitions WHERE process_id = $1 AND version = $2",
    )
    .bind(process_id)
    .bind(version)
    .fetch_optional(pool)
    .await?;
    Ok(fields.map_or_else(Vec::new, |fields| fields.0))
}

pub async fn insert_instance(
    connection: &mut PgConnection,
    id: Uuid,
    deployment: &Deployment,
    user: &str,
    user_name: Option<&str>,
    parent: Option<Uuid>,
    name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO instances (id, process_id, version, created_by, created_by_name, parent_instance_id, name)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(deployment.process_id)
    .bind(deployment.version)
    .bind(user)
    .bind(user_name)
    .bind(parent)
    .bind(name)
    .execute(connection)
    .await?;
    Ok(())
}

/// Assigns a role task to one member, or to nobody (issue #80).
pub async fn assign_task(
    connection: &mut PgConnection,
    task: Uuid,
    user: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE tasks SET assigned_to = $2 WHERE id = $1")
        .bind(task)
        .bind(user)
        .execute(connection)
        .await?;
    Ok(())
}

pub async fn rename_instance(
    connection: &mut PgConnection,
    id: Uuid,
    name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE instances SET name = $2 WHERE id = $1")
        .bind(id)
        .bind(name)
        .execute(connection)
        .await?;
    Ok(())
}

pub async fn find_instance(pool: &PgPool, id: Uuid) -> Result<Option<InstanceRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {INSTANCE_COLUMNS}
         FROM instances i
         JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version
         WHERE i.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Locks the instance for this transaction, so its tokens move one action at a time.
pub async fn lock_instance(connection: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM instances WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_one(connection)
        .await?;
    Ok(())
}

pub async fn complete_instance(connection: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE instances SET completed_at = now(), end_reason = 'completed' WHERE id = $1",
    )
    .bind(id)
    .execute(connection)
    .await?;
    Ok(())
}

/// Ends a running instance early (`withdrawn` or `cancelled`): removes its open
/// tasks and waiting joins. Returns the node ids of the tasks that were open,
/// or `None` if the instance had ended already. Call with the instance locked.
pub async fn end_instance(
    connection: &mut PgConnection,
    id: Uuid,
    reason: &str,
) -> Result<Option<Vec<String>>, sqlx::Error> {
    let ended = sqlx::query(
        "UPDATE instances SET completed_at = now(), end_reason = $2
         WHERE id = $1 AND completed_at IS NULL",
    )
    .bind(id)
    .bind(reason)
    .execute(&mut *connection)
    .await?;
    if ended.rows_affected() == 0 {
        return Ok(None);
    }
    let open: Vec<String> = sqlx::query_scalar(
        "DELETE FROM tasks WHERE instance_id = $1 AND completed_at IS NULL RETURNING node_id",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query("DELETE FROM waiting_tokens WHERE instance_id = $1")
        .bind(id)
        .execute(&mut *connection)
        .await?;
    Ok(Some(open))
}

pub async fn joins_of(connection: &mut PgConnection, id: Uuid) -> Result<Joins, sqlx::Error> {
    let rows: Vec<(String, i32)> =
        sqlx::query_as("SELECT gateway_id, tokens FROM waiting_tokens WHERE instance_id = $1")
            .bind(id)
            .fetch_all(connection)
            .await?;
    Ok(rows.into_iter().collect())
}

pub async fn set_joins(
    connection: &mut PgConnection,
    id: Uuid,
    joins: &Joins,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM waiting_tokens WHERE instance_id = $1")
        .bind(id)
        .execute(&mut *connection)
        .await?;
    for (gateway, tokens) in joins {
        sqlx::query(
            "INSERT INTO waiting_tokens (instance_id, gateway_id, tokens) VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(gateway)
        .bind(tokens)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

pub async fn insert_task(
    connection: &mut PgConnection,
    instance_id: Uuid,
    task: &NewTask<'_>,
) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO tasks (id, instance_id, node_id, name, element, role, assignee, action,
             next_attempt_at, due_on)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8,
                 CASE WHEN $8::text IS NULL OR $8 = 'call' THEN NULL ELSE now() END, $9)",
    )
    .bind(id)
    .bind(instance_id)
    .bind(task.node_id)
    .bind(task.name)
    .bind(task.element)
    .bind(task.role)
    .bind(task.assignee)
    .bind(task.action)
    .bind(task.due_on)
    .execute(connection)
    .await?;
    Ok(id)
}

pub async fn find_task(pool: &PgPool, id: Uuid) -> Result<Option<TaskRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TASK_COLUMNS} FROM {TASK_JOINS} WHERE t.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Marks an open task as done; returns `false` if someone was faster.
pub async fn complete_task(
    connection: &mut PgConnection,
    id: Uuid,
    user: &str,
    comment: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE tasks SET completed_at = now(), completed_by = $2, comment = $3
         WHERE id = $1 AND completed_at IS NULL",
    )
    .bind(id)
    .bind(user)
    .bind(comment)
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// A value in the data pool of an instance (ADR 15).
#[derive(Debug, Clone, FromRow)]
pub struct ValueRow {
    pub instance_id: Uuid,
    pub key: String,
    pub label: String,
    #[sqlx(rename = "type")]
    pub field_type: String,
    pub value: sqlx::types::Json<serde_json::Value>,
    /// `None` for a value handed over by a call task (ADR 19).
    pub task_id: Option<Uuid>,
    pub changed_by: String,
    pub changed_at: OffsetDateTime,
}

/// The current values of the instances, by instance and label.
pub async fn values_of(
    connection: &mut PgConnection,
    instances: &[Uuid],
) -> Result<Vec<ValueRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT instance_id, key, label, type, value, task_id, changed_by, changed_at
         FROM instance_values WHERE instance_id = ANY($1)
         ORDER BY instance_id, changed_at, key",
    )
    .bind(instances)
    .fetch_all(connection)
    .await
}

/// A field's value as written by a completed task.
pub struct NewValue<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub field_type: &'a str,
    /// `None` clears the value.
    pub value: Option<&'a serde_json::Value>,
}

/// Writes or clears a value of the instance's data pool.
pub async fn write_value(
    connection: &mut PgConnection,
    instance_id: Uuid,
    task_id: Option<Uuid>,
    user: &str,
    new: &NewValue<'_>,
) -> Result<(), sqlx::Error> {
    if let Some(value) = new.value {
        sqlx::query(
            "INSERT INTO instance_values (instance_id, key, label, type, value, task_id, changed_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (instance_id, key) DO UPDATE
             SET label = $3, type = $4, value = $5, task_id = $6, changed_by = $7, changed_at = now()",
        )
        .bind(instance_id)
        .bind(new.key)
        .bind(new.label)
        .bind(new.field_type)
        .bind(sqlx::types::Json(value))
        .bind(task_id)
        .bind(user)
        .execute(connection)
        .await?;
    } else {
        sqlx::query("DELETE FROM instance_values WHERE instance_id = $1 AND key = $2")
            .bind(instance_id)
            .bind(new.key)
            .execute(connection)
            .await?;
    }
    Ok(())
}

pub async fn open_task_count(connection: &mut PgConnection, id: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM tasks WHERE instance_id = $1 AND completed_at IS NULL")
        .bind(id)
        .fetch_one(connection)
        .await
}

/// Open tasks of the roles, the caller's own tasks, and tasks of the people
/// the caller stands in for – except their tasks as creator, and in instances
/// the caller started (nobody approves their own instance, ADR 10).
pub async fn open_tasks_for(
    pool: &PgPool,
    roles: &[String],
    persons: &[String],
    caller: &str,
) -> Result<Vec<TaskRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TASK_COLUMNS} FROM {TASK_JOINS}
         WHERE t.completed_at IS NULL AND t.child_instance_id IS NULL
           AND (t.role = ANY($1) OR t.assignee = $3
                OR (t.assignee = ANY($2) AND t.assignee <> i.created_by AND i.created_by <> $3))
         ORDER BY t.opened_at, t.id
         LIMIT 500"
    )))
    .bind(roles)
    .bind(persons)
    .bind(caller)
    .fetch_all(pool)
    .await
}

/// All tasks of the instances, oldest first.
pub async fn tasks_of(pool: &PgPool, instances: &[Uuid]) -> Result<Vec<TaskRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TASK_COLUMNS} FROM {TASK_JOINS}
         WHERE t.instance_id = ANY($1)
         ORDER BY t.opened_at, t.id"
    )))
    .bind(instances)
    .fetch_all(pool)
    .await
}

pub async fn insert_event(
    connection: &mut PgConnection,
    instance_id: Uuid,
    actor: &str,
    kind: &str,
    task: Option<(Uuid, &str)>,
    details: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO events (instance_id, actor, kind, task_id, node_id, details)
         VALUES ($1, $2, $3, $4, $5, $6::jsonb) RETURNING id",
    )
    .bind(instance_id)
    .bind(actor)
    .bind(kind)
    .bind(task.map(|(id, _)| id))
    .bind(task.map(|(_, node)| node))
    .bind(details.to_string())
    .fetch_one(&mut *connection)
    .await?;
    if NOTIFIED_KINDS.contains(&kind) {
        sqlx::query("INSERT INTO notify_outbox (event_id) VALUES ($1)")
            .bind(id)
            .execute(connection)
            .await?;
    }
    Ok(())
}

/// Processes the user takes part in through instances (ADR 14), sorted.
pub async fn involved_processes(
    pool: &PgPool,
    user: &str,
    persons: &[String],
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT process_id FROM instances WHERE created_by = $1
         UNION
         SELECT i.process_id FROM tasks t JOIN instances i ON i.id = t.instance_id
         WHERE t.completed_by = $1
            OR (t.completed_at IS NULL AND t.assignee = ANY($2)
                AND (t.assignee = $1 OR t.assignee <> i.created_by))
         ORDER BY 1",
    )
    .bind(user)
    .bind(persons)
    .fetch_all(pool)
    .await
}

/// Events someone hears about (ADR 13): a new task, an assigned one (issue #80), an ended instance.
const NOTIFIED_KINDS: &[&str] = &[
    "task_opened",
    "reminded",
    "assigned",
    "completed",
    "withdrawn",
    "cancelled",
];

/// An outbox entry with what a message needs.
#[derive(Debug, FromRow)]
pub struct OutboxRow {
    pub event_id: i64,
    pub kind: String,
    pub actor: String,
    pub instance_id: Uuid,
    pub created_by: String,
    pub created_by_name: Option<String>,
    pub process_name: String,
    pub details: String,
    /// Only for open tasks; `None` once the task is done or gone.
    pub task_name: Option<String>,
    pub task_role: Option<String>,
    pub task_assignee: Option<String>,
    pub task_assigned_to: Option<String>,
}

/// The oldest outbox entries, locked for this loop.
pub async fn pending_outbox(
    connection: &mut PgConnection,
    limit: i64,
) -> Result<Vec<OutboxRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT o.event_id, e.kind, e.actor, e.instance_id, i.created_by, i.created_by_name,
                d.name AS process_name, e.details::text AS details,
                t.name AS task_name, t.role AS task_role, t.assignee AS task_assignee,
                t.assigned_to AS task_assigned_to
         FROM notify_outbox o
         JOIN events e ON e.id = o.event_id
         JOIN instances i ON i.id = e.instance_id
         JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version
         LEFT JOIN tasks t ON t.id = e.task_id AND t.completed_at IS NULL
         ORDER BY o.event_id
         LIMIT $1
         FOR UPDATE OF o SKIP LOCKED",
    )
    .bind(limit)
    .fetch_all(connection)
    .await
}

pub async fn remove_outbox(
    connection: &mut PgConnection,
    event_ids: &[i64],
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM notify_outbox WHERE event_id = ANY($1)")
        .bind(event_ids)
        .execute(connection)
        .await?;
    Ok(())
}

/// Gives up on entries older than a day, e.g. while notify is not deployed.
pub async fn drop_stale_outbox(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let dropped = sqlx::query(
        "DELETE FROM notify_outbox o USING events e
         WHERE e.id = o.event_id AND e.at < now() - interval '1 day'",
    )
    .execute(pool)
    .await?;
    Ok(dropped.rows_affected())
}

pub async fn events_of(pool: &PgPool, instance_id: Uuid) -> Result<Vec<EventRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT at, actor, kind, task_id, node_id, details::text AS details
         FROM events WHERE instance_id = $1 ORDER BY id",
    )
    .bind(instance_id)
    .fetch_all(pool)
    .await
}

/// Which instances a list shows; see [`InstanceFilter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Started by the caller.
    Mine,
    /// Started by the caller, or with a task the caller completed or may complete now.
    Involved,
    /// Everything the caller may see (ADR 12).
    Visible,
}

impl Scope {
    const fn key(self) -> &'static str {
        match self {
            Self::Mine => "mine",
            Self::Involved => "involved",
            Self::Visible => "visible",
        }
    }
}

/// Who asks, for the visibility rules of ADR 12.
pub struct Viewer<'a> {
    pub user: &'a str,
    pub is_admin: bool,
    pub roles: &'a [String],
    /// The caller and the people the caller stands in for right now.
    pub persons: &'a [String],
}

pub struct InstanceFilter<'a> {
    pub scope: Scope,
    /// `Some(true)`: running only, `Some(false)`: completed only.
    pub running: Option<bool>,
    pub process_id: Option<Uuid>,
    pub version: Option<i32>,
    /// Part of the flow's name or of the starter's name or id, ignoring case.
    pub text: Option<&'a str>,
}

/// The conditions shared by list, count and statistics; binds $1 to $9.
/// A role that had a task in an instance, open or done, lets all its members
/// see it (ADR 12); a person sees it while their task is open or once done.
const INSTANCE_FILTER: &str = "
    (CASE $1
        WHEN 'mine' THEN i.created_by = $2
        WHEN 'involved' THEN i.created_by = $2 OR EXISTS (
            SELECT 1 FROM tasks t WHERE t.instance_id = i.id AND (t.completed_by = $2
                OR t.role = ANY($4)
                OR (t.completed_at IS NULL AND (t.assignee = $2
                    OR (t.assignee = ANY($5) AND t.assignee <> i.created_by)))))
        ELSE $3 OR i.created_by = $2 OR d.owner_role = ANY($4) OR EXISTS (
            SELECT 1 FROM tasks t WHERE t.instance_id = i.id AND (t.completed_by = $2
                OR t.role = ANY($4)
                OR (t.completed_at IS NULL AND (t.assignee = $2
                    OR (t.assignee = ANY($5) AND t.assignee <> i.created_by)))))
    END)
    AND ($6::boolean IS NULL OR (i.completed_at IS NULL) = $6)
    AND ($7::uuid IS NULL OR i.process_id = $7)
    AND ($8::integer IS NULL OR i.version = $8)
    AND ($9::text IS NULL OR i.name ILIKE $9 OR d.name ILIKE $9 OR i.created_by_name ILIKE $9
         OR i.created_by ILIKE $9)
    AND i.deleted_at IS NULL";

/// `%text%` for ILIKE, with the wildcards in `text` escaped.
fn like_pattern(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn bind_filter<'q, O>(
    query: sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
    viewer: &Viewer<'q>,
    filter: &InstanceFilter<'q>,
) -> sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments> {
    query
        .bind(filter.scope.key())
        .bind(viewer.user)
        .bind(viewer.is_admin)
        .bind(viewer.roles)
        .bind(viewer.persons)
        .bind(filter.running)
        .bind(filter.process_id)
        .bind(filter.version)
        .bind(filter.text.map(like_pattern))
}

/// One page of instances, newest first, and how many match in all.
pub async fn list_instances(
    pool: &PgPool,
    viewer: &Viewer<'_>,
    filter: &InstanceFilter<'_>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<InstanceRow>, i64), sqlx::Error> {
    let from = "FROM instances i
         JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version";
    let rows = bind_filter(
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {INSTANCE_COLUMNS} {from} WHERE {INSTANCE_FILTER}
             ORDER BY i.created_at DESC, i.id LIMIT $10 OFFSET $11"
        ))),
        viewer,
        filter,
    )
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    let (total,): (i64,) = bind_filter(
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) {from} WHERE {INSTANCE_FILTER}"
        ))),
        viewer,
        filter,
    )
    .fetch_one(pool)
    .await?;
    Ok((rows, total))
}

/// Running and completed instances per version of a process that the viewer may see.
pub async fn instance_counts(
    pool: &PgPool,
    viewer: &Viewer<'_>,
    process_id: Uuid,
) -> Result<Vec<(i32, i64, i64)>, sqlx::Error> {
    let filter = InstanceFilter {
        scope: Scope::Visible,
        running: None,
        process_id: Some(process_id),
        version: None,
        text: None,
    };
    bind_filter(
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT i.version,
                 count(*) FILTER (WHERE i.completed_at IS NULL),
                 count(*) FILTER (WHERE i.completed_at IS NOT NULL)
             FROM instances i
             JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version
             WHERE {INSTANCE_FILTER}
             GROUP BY i.version ORDER BY i.version DESC"
        ))),
        viewer,
        &filter,
    )
    .fetch_all(pool)
    .await
}

/// How long a deleted instance can be restored (issue #66).
pub const TRASH_DAYS: i32 = 7;

/// Moves an ended instance to the trash; `false` if it is running or deleted already.
pub async fn delete_instance(pool: &PgPool, id: Uuid, user: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE instances SET deleted_at = now(), deleted_by = $2
         WHERE id = $1 AND completed_at IS NOT NULL AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Ended instances whose end lies more than `months` back, not yet in the
/// trash; with `apply`, they go there (issue #69). Returns how many.
pub async fn trash_ended_before(
    pool: &PgPool,
    months: i32,
    user: &str,
    apply: bool,
) -> Result<i64, sqlx::Error> {
    const OLD: &str = "completed_at IS NOT NULL AND deleted_at IS NULL
        AND completed_at < now() - make_interval(months => $1)";
    if !apply {
        return sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM instances WHERE {OLD}"
        )))
        .bind(months)
        .fetch_one(pool)
        .await;
    }
    let result = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE instances SET deleted_at = now(), deleted_by = $2 WHERE {OLD}"
    )))
    .bind(months)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(i64::try_from(result.rows_affected()).unwrap_or(i64::MAX))
}

/// Takes an instance out of the trash; `false` if it is not there.
pub async fn restore_instance(pool: &PgPool, id: Uuid) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE instances SET deleted_at = NULL, deleted_by = NULL
         WHERE id = $1 AND deleted_at IS NOT NULL",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Instances in the trash the viewer may restore: all for admins, else those
/// of flows owned by one of the viewer's roles. Newest deletion first.
pub async fn deleted_instances(
    pool: &PgPool,
    is_admin: bool,
    roles: &[String],
) -> Result<Vec<InstanceRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {INSTANCE_COLUMNS}
         FROM instances i
         JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version
         WHERE i.deleted_at IS NOT NULL AND ($1 OR d.owner_role = ANY($2))
         ORDER BY i.deleted_at DESC, i.id"
    )))
    .bind(is_admin)
    .bind(roles)
    .fetch_all(pool)
    .await
}

/// Removes instances that were in the trash longer than [`TRASH_DAYS`], with
/// everything that belongs to them. Returns how many.
pub async fn purge_deleted_instances(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM instances
         WHERE deleted_at < now() - make_interval(days => $1) FOR UPDATE",
    )
    .bind(TRASH_DAYS)
    .fetch_all(&mut *transaction)
    .await?;
    if ids.is_empty() {
        return Ok(0);
    }
    for statement in [
        "DELETE FROM notify_outbox o USING events e WHERE o.event_id = e.id AND e.instance_id = ANY($1)",
        "DELETE FROM instance_values WHERE instance_id = ANY($1)",
        "DELETE FROM documents WHERE instance_id = ANY($1)",
        "DELETE FROM waiting_tokens WHERE instance_id = ANY($1)",
        "DELETE FROM events WHERE instance_id = ANY($1)",
        "DELETE FROM tasks WHERE instance_id = ANY($1)",
        "DELETE FROM instances WHERE id = ANY($1)",
    ] {
        sqlx::query(statement)
            .bind(&ids)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(ids.len() as u64)
}

/// Running instances, newest first, for the look-ahead of upcoming tasks.
pub async fn running_instances(pool: &PgPool, limit: i64) -> Result<Vec<InstanceRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {INSTANCE_COLUMNS}
         FROM instances i
         JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version
         WHERE i.completed_at IS NULL
         ORDER BY i.created_at DESC, i.id
         LIMIT $1"
    )))
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// An automatic task the worker takes now (ADR 18).
#[derive(Debug, FromRow)]
pub struct DueTask {
    pub id: Uuid,
    /// Including this one.
    pub attempts: i32,
}

/// Takes the next due automatic task and counts the attempt. Unless the task
/// is finished before, the next attempt follows after 1 minute, then
/// 5 minutes, then hourly; this also covers a worker that stopped midway.
pub async fn claim_due_task(pool: &PgPool) -> Result<Option<DueTask>, sqlx::Error> {
    sqlx::query_as(
        "UPDATE tasks SET attempts = attempts + 1,
             next_attempt_at = now() + CASE attempts WHEN 0 THEN interval '1 minute'
                 WHEN 1 THEN interval '5 minutes' ELSE interval '1 hour' END
         WHERE id = (
             SELECT t.id FROM tasks t JOIN instances i ON i.id = t.instance_id
             WHERE t.action IS NOT NULL AND t.completed_at IS NULL AND i.completed_at IS NULL
               AND t.next_attempt_at <= now()
             ORDER BY t.next_attempt_at LIMIT 1 FOR UPDATE OF t SKIP LOCKED)
         RETURNING id, attempts",
    )
    .fetch_optional(pool)
    .await
}

/// Remembers why an attempt failed; the task stays open for the next one.
pub async fn set_task_error(pool: &PgPool, id: Uuid, error: &Texts) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE tasks SET last_error = $2, last_error_en = $3 WHERE id = $1")
        .bind(id)
        .bind(&error.de)
        .bind(&error.en)
        .execute(pool)
        .await?;
    Ok(())
}

/// The task could not even start (Store or directory away, no supervisor):
/// that is no attempt of its own; try again in 5 minutes.
pub async fn postpone_task(pool: &PgPool, id: Uuid, error: &Texts) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET attempts = greatest(attempts - 1, 0), last_error = $2, last_error_en = $3,
             next_attempt_at = now() + interval '5 minutes'
         WHERE id = $1",
    )
    .bind(id)
    .bind(&error.de)
    .bind(&error.en)
    .execute(pool)
    .await?;
    Ok(())
}

/// Whose work led to the task (`bearbeiter`): who opened it, or behind a
/// chain of automatic tasks the last person who completed a task or started.
pub async fn opened_by(
    pool: &PgPool,
    task_id: Uuid,
    automation_actor: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT actor FROM events
         WHERE instance_id = (SELECT instance_id FROM tasks WHERE id = $1)
           AND actor <> $2
           AND id <= (SELECT coalesce(min(id), 0) FROM events
                      WHERE task_id = $1 AND kind = 'task_opened')
           AND kind IN ('started', 'task_completed')
         ORDER BY id DESC LIMIT 1",
    )
    .bind(task_id)
    .bind(automation_actor)
    .fetch_optional(pool)
    .await
}

/// The latest document of a document task in an instance.
pub async fn latest_document(
    connection: &mut PgConnection,
    instance_id: Uuid,
    node_id: &str,
) -> Result<Option<DocumentRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, instance_id, node_id, name, media_type, content, created_at, from_instance_id
         FROM documents WHERE instance_id = $1 AND node_id = $2
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(instance_id)
    .bind(node_id)
    .fetch_optional(connection)
    .await
}

/// One document, for the download.
pub async fn find_document(pool: &PgPool, id: Uuid) -> Result<Option<DocumentRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, instance_id, node_id, name, media_type, content, created_at, from_instance_id
         FROM documents WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// A document written by a document task.
#[derive(Debug, Clone, FromRow)]
pub struct DocumentRow {
    pub id: Uuid,
    pub instance_id: Uuid,
    pub node_id: String,
    pub name: String,
    pub media_type: String,
    pub content: String,
    pub created_at: OffsetDateTime,
    /// Copied from that instance by a call task (ADR 19).
    pub from_instance_id: Option<Uuid>,
}

pub struct NewDocument<'a> {
    pub instance_id: Uuid,
    /// `None` for a copy handed over by a call (ADR 19).
    pub task_id: Option<Uuid>,
    pub from_instance_id: Option<Uuid>,
    pub node_id: &'a str,
    pub name: &'a str,
    pub media_type: &'a str,
    pub content: &'a str,
}

pub async fn insert_document(
    connection: &mut PgConnection,
    document: &NewDocument<'_>,
) -> Result<Uuid, sqlx::Error> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO documents (id, instance_id, task_id, node_id, name, media_type, content,
             from_instance_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(document.instance_id)
    .bind(document.task_id)
    .bind(document.node_id)
    .bind(document.name)
    .bind(document.media_type)
    .bind(document.content)
    .bind(document.from_instance_id)
    .execute(connection)
    .await?;
    Ok(id)
}

/// The documents of an instance, oldest first.
pub async fn documents_of(
    pool: &PgPool,
    instance_id: Uuid,
) -> Result<Vec<DocumentRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, instance_id, node_id, name, media_type, content, created_at, from_instance_id
         FROM documents WHERE instance_id = $1 ORDER BY created_at, id",
    )
    .bind(instance_id)
    .fetch_all(pool)
    .await
}

/// Links a call task to the instance it started; `false` if the task is done
/// or waits for another one already (ADR 19).
pub async fn set_task_child(
    connection: &mut PgConnection,
    task_id: Uuid,
    child: Uuid,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE tasks SET child_instance_id = $2
         WHERE id = $1 AND completed_at IS NULL AND child_instance_id IS NULL",
    )
    .bind(task_id)
    .bind(child)
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// An instance ended: the call task waiting for it becomes due for the worker.
pub async fn wake_caller(connection: &mut PgConnection, child: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET next_attempt_at = now()
         WHERE child_instance_id = $1 AND completed_at IS NULL",
    )
    .bind(child)
    .execute(connection)
    .await?;
    Ok(())
}

/// The started instance did not finish: the call task can be started again.
pub async fn reset_call_task(
    connection: &mut PgConnection,
    task_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tasks SET child_instance_id = NULL, next_attempt_at = NULL, attempts = 0,
             last_error = NULL, last_error_en = NULL
         WHERE id = $1 AND completed_at IS NULL",
    )
    .bind(task_id)
    .execute(connection)
    .await?;
    Ok(())
}

/// Running instances started by call tasks of `parent`.
pub async fn running_children(
    connection: &mut PgConnection,
    parent: Uuid,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM instances WHERE parent_instance_id = $1 AND completed_at IS NULL ORDER BY id",
    )
    .bind(parent)
    .fetch_all(connection)
    .await
}

/// Nothing to do until the instance a call task waits for ends.
pub async fn sleep_task(pool: &PgPool, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE tasks SET next_attempt_at = NULL, attempts = 0 WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Today in the time zone `zone`, as PostgreSQL knows it (ADR 22).
pub async fn today(connection: &mut PgConnection, zone: &str) -> Result<Date, sqlx::Error> {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE $1)::date")
        .bind(zone)
        .fetch_one(connection)
        .await
}

/// What the durations of an instance's version count with (ADR 22, issue #151).
#[derive(Debug, Clone, Default)]
pub struct VersionDays {
    /// Working days of its call tasks, by task id.
    pub call_days: HashMap<String, f64>,
    /// How long a working day was when the version was deployed.
    pub day_minutes: u32,
}

pub async fn version_days(
    connection: &mut PgConnection,
    instance_id: Uuid,
) -> Result<VersionDays, sqlx::Error> {
    let row: Option<(sqlx::types::Json<HashMap<String, f64>>, i32)> = sqlx::query_as(
        "SELECT d.call_days, d.day_minutes FROM definitions d
         JOIN instances i ON i.process_id = d.process_id AND i.version = d.version
         WHERE i.id = $1",
    )
    .bind(instance_id)
    .fetch_optional(connection)
    .await?;
    Ok(
        row.map_or_else(VersionDays::default, |(call_days, day_minutes)| {
            VersionDays {
                call_days: call_days.0,
                day_minutes: u32::try_from(day_minutes).unwrap_or(480),
            }
        }),
    )
}

/// A task to remind of (ADR 22).
#[derive(Debug, FromRow)]
pub struct TaskToRemind {
    pub id: Uuid,
    pub instance_id: Uuid,
    pub node_id: String,
    pub due_on: Date,
}

/// Marks the open tasks to remind of now and returns them: due today once it
/// is `hour` o'clock in `zone`, or due before and not reminded yet (the engine
/// was down). Tasks done by people and call tasks not started yet; running
/// instances only.
pub async fn take_due_tasks(
    connection: &mut PgConnection,
    zone: &str,
    hour: u8,
) -> Result<Vec<TaskToRemind>, sqlx::Error> {
    sqlx::query_as(
        "UPDATE tasks t SET reminded_at = now()
         FROM instances i
         WHERE i.id = t.instance_id AND i.completed_at IS NULL AND i.deleted_at IS NULL
           AND t.completed_at IS NULL AND t.reminded_at IS NULL AND t.due_on IS NOT NULL
           AND (t.action IS NULL OR (t.action = 'call' AND t.child_instance_id IS NULL))
           AND (t.due_on < (now() AT TIME ZONE $1)::date
                OR (t.due_on = (now() AT TIME ZONE $1)::date
                    AND extract(hour FROM now() AT TIME ZONE $1) >= $2))
         RETURNING t.id, t.instance_id, t.node_id, t.due_on",
    )
    .bind(zone)
    .bind(i32::from(hour))
    .fetch_all(connection)
    .await
}
