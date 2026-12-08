//! SQL of the Store. Tables live in the `store` schema, set as `search_path`.

use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, FromRow)]
pub struct ProcessRow {
    pub id: Uuid,
    pub name: String,
    pub created_at: OffsetDateTime,
    pub created_by: String,
    pub draft_updated_at: Option<OffsetDateTime>,
    pub draft_updated_by: Option<String>,
    pub latest_version: Option<i32>,
    /// Key of the role that owns the process; `None` for processes from before roles.
    pub owner_role: Option<String>,
    pub archived_at: Option<OffsetDateTime>,
}

/// Columns of [`ProcessRow`], selected from `processes p`.
const PROCESS_COLUMNS: &str = "p.id, p.name, p.created_at, p.created_by, p.draft_updated_at,
    p.draft_updated_by, p.owner_role, p.archived_at,
    (SELECT max(v.number) FROM versions v WHERE v.process_id = p.id) AS latest_version";

#[derive(Debug, FromRow)]
pub struct VersionRow {
    pub process_id: Uuid,
    pub number: i32,
    pub xml: String,
    pub created_at: OffsetDateTime,
    pub created_by: String,
}

#[derive(Debug, FromRow)]
pub struct VersionSummaryRow {
    pub number: i32,
    pub created_at: OffsetDateTime,
    pub created_by: String,
}

/// All processes, sorted by name; archived ones only if `include_archived`.
pub async fn list_processes(
    pool: &PgPool,
    include_archived: bool,
) -> Result<Vec<ProcessRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PROCESS_COLUMNS} FROM processes p
         WHERE $1 OR p.archived_at IS NULL
         ORDER BY lower(p.name), p.id"
    )))
    .bind(include_archived)
    .fetch_all(pool)
    .await
}

pub async fn find_process(pool: &PgPool, id: Uuid) -> Result<Option<ProcessRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PROCESS_COLUMNS} FROM processes p WHERE p.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

pub async fn insert_process(
    pool: &PgPool,
    id: Uuid,
    name: &str,
    owner_role: &str,
    user: &str,
) -> Result<ProcessRow, sqlx::Error> {
    sqlx::query("INSERT INTO processes (id, name, owner_role, created_by) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(name)
        .bind(owner_role)
        .bind(user)
        .execute(pool)
        .await?;
    find_process(pool, id)
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

/// Changes name and owner role; `None` keeps the current value.
pub async fn update_process(
    pool: &PgPool,
    id: Uuid,
    name: Option<&str>,
    owner_role: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE processes SET name = coalesce($2, name), owner_role = coalesce($3, owner_role)
         WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(owner_role)
    .execute(pool)
    .await?;
    Ok(())
}

/// What happened to a removed process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Never deployed: gone.
    Deleted,
    /// Deployed versions exist: kept read-only, hidden from the list.
    Archived,
}

/// Deletes a process that was never deployed, else archives it, in one transaction.
pub async fn remove_process(pool: &PgPool, id: Uuid, user: &str) -> Result<Removal, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query("SELECT id FROM processes WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    let deployed: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM versions WHERE process_id = $1)")
            .bind(id)
            .fetch_one(&mut *transaction)
            .await?;
    let removal = if deployed {
        sqlx::query("UPDATE processes SET archived_at = now(), archived_by = $2 WHERE id = $1")
            .bind(id)
            .bind(user)
            .execute(&mut *transaction)
            .await?;
        Removal::Archived
    } else {
        sqlx::query("DELETE FROM processes WHERE id = $1")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        Removal::Deleted
    };
    transaction.commit().await?;
    Ok(removal)
}

/// Returns `None` if the process does not exist, `Some(None)` if it has no draft.
pub async fn find_draft(pool: &PgPool, id: Uuid) -> Result<Option<Option<String>>, sqlx::Error> {
    sqlx::query_scalar("SELECT draft_xml FROM processes WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// Saves the draft; returns `false` if the process does not exist.
pub async fn save_draft(
    pool: &PgPool,
    id: Uuid,
    xml: &str,
    user: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE processes SET draft_xml = $2, draft_updated_at = now(), draft_updated_by = $3
         WHERE id = $1",
    )
    .bind(id)
    .bind(xml)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Like [`find_draft`], but locks the process row until the transaction ends.
pub async fn lock_draft(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<Option<String>>, sqlx::Error> {
    sqlx::query_scalar("SELECT draft_xml FROM processes WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(connection)
        .await
}

/// Returns number and XML of the newest version.
pub async fn latest_version(
    connection: &mut PgConnection,
    process_id: Uuid,
) -> Result<Option<(i32, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number, xml FROM versions WHERE process_id = $1 ORDER BY number DESC LIMIT 1",
    )
    .bind(process_id)
    .fetch_optional(connection)
    .await
}

pub async fn insert_version(
    connection: &mut PgConnection,
    process_id: Uuid,
    number: i32,
    xml: &str,
    user: &str,
) -> Result<VersionRow, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO versions (process_id, number, xml, created_by) VALUES ($1, $2, $3, $4)
         RETURNING process_id, number, xml, created_at, created_by",
    )
    .bind(process_id)
    .bind(number)
    .bind(xml)
    .bind(user)
    .fetch_one(connection)
    .await
}

pub async fn list_versions(
    pool: &PgPool,
    process_id: Uuid,
) -> Result<Vec<VersionSummaryRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number, created_at, created_by FROM versions WHERE process_id = $1 ORDER BY number",
    )
    .bind(process_id)
    .fetch_all(pool)
    .await
}

pub async fn find_version(
    pool: &PgPool,
    process_id: Uuid,
    number: i32,
) -> Result<Option<VersionRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT process_id, number, xml, created_at, created_by
         FROM versions WHERE process_id = $1 AND number = $2",
    )
    .bind(process_id)
    .bind(number)
    .fetch_optional(pool)
    .await
}
