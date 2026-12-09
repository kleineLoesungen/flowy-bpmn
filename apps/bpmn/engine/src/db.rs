//! Database access of the engine (`engine` schema, ADR 4, ADR 12).

use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::flow::Joins;
use crate::services::Deployment;

#[derive(Debug, Clone, FromRow)]
pub struct InstanceRow {
    pub id: Uuid,
    pub process_id: Uuid,
    pub version: i32,
    pub process_name: String,
    pub owner_role: Option<String>,
    pub created_by: String,
    pub created_by_name: Option<String>,
    pub created_at: OffsetDateTime,
    pub completed_at: Option<OffsetDateTime>,
}

const INSTANCE_COLUMNS: &str = "i.id, i.process_id, i.version, d.name AS process_name,
    d.owner_role, i.created_by, i.created_by_name, i.created_at, i.completed_at";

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
    pub process_id: Uuid,
    pub version: i32,
    pub process_name: String,
    pub instance_created_by: String,
    pub instance_created_by_name: Option<String>,
    pub instance_created_at: OffsetDateTime,
}

const TASK_COLUMNS: &str = "t.id, t.instance_id, t.node_id, t.name, t.element, t.role,
    t.assignee, t.opened_at, t.completed_at, t.completed_by, i.process_id, i.version,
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

/// A task to open; exactly one of `role` and `assignee` is set.
pub struct NewTask<'a> {
    pub node_id: &'a str,
    pub name: &'a str,
    pub element: Option<&'a str>,
    pub role: Option<&'a str>,
    pub assignee: Option<&'a str>,
}

/// Keeps a copy of a deployed version; versions never change, so a copy is final.
pub async fn store_definition(
    connection: &mut PgConnection,
    deployment: &Deployment,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO definitions (process_id, version, name, owner_role, xml)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (process_id, version) DO NOTHING",
    )
    .bind(deployment.process_id)
    .bind(deployment.version)
    .bind(&deployment.name)
    .bind(&deployment.owner_role)
    .bind(&deployment.xml)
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

pub async fn insert_instance(
    connection: &mut PgConnection,
    id: Uuid,
    deployment: &Deployment,
    user: &str,
    user_name: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO instances (id, process_id, version, created_by, created_by_name)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(deployment.process_id)
    .bind(deployment.version)
    .bind(user)
    .bind(user_name)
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

pub async fn instances_created_by(
    pool: &PgPool,
    user: &str,
) -> Result<Vec<InstanceRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {INSTANCE_COLUMNS}
         FROM instances i
         JOIN definitions d ON d.process_id = i.process_id AND d.version = i.version
         WHERE i.created_by = $1
         ORDER BY i.created_at DESC, i.id
         LIMIT 200"
    )))
    .bind(user)
    .fetch_all(pool)
    .await
}

pub async fn complete_instance(connection: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE instances SET completed_at = now() WHERE id = $1")
        .bind(id)
        .execute(connection)
        .await?;
    Ok(())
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
        "INSERT INTO tasks (id, instance_id, node_id, name, element, role, assignee)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(instance_id)
    .bind(task.node_id)
    .bind(task.name)
    .bind(task.element)
    .bind(task.role)
    .bind(task.assignee)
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
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE tasks SET completed_at = now(), completed_by = $2
         WHERE id = $1 AND completed_at IS NULL",
    )
    .bind(id)
    .bind(user)
    .execute(connection)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn open_task_count(connection: &mut PgConnection, id: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM tasks WHERE instance_id = $1 AND completed_at IS NULL")
        .bind(id)
        .fetch_one(connection)
        .await
}

/// Open tasks of the roles, and person tasks of `persons` in instances the
/// caller did not start (nobody approves their own instance, ADR 10).
pub async fn open_tasks_for(
    pool: &PgPool,
    roles: &[String],
    persons: &[String],
    caller: &str,
) -> Result<Vec<TaskRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TASK_COLUMNS} FROM {TASK_JOINS}
         WHERE t.completed_at IS NULL
           AND (t.role = ANY($1) OR (t.assignee = ANY($2) AND i.created_by <> $3))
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
    sqlx::query(
        "INSERT INTO events (instance_id, actor, kind, task_id, node_id, details)
         VALUES ($1, $2, $3, $4, $5, $6::jsonb)",
    )
    .bind(instance_id)
    .bind(actor)
    .bind(kind)
    .bind(task.map(|(id, _)| id))
    .bind(task.map(|(_, node)| node))
    .bind(details.to_string())
    .execute(connection)
    .await?;
    Ok(())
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
