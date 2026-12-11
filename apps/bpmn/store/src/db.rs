//! SQL of the Store. Tables live in the `store` schema, set as `search_path`.

use flowy_bpmn_model::References;
use flowy_bpmn_model::fields::Field;
use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, FromRow)]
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
    /// Visible only to those involved (ADR 14).
    pub locked: bool,
    /// Roles and catalog elements the draft refers to.
    pub draft_roles: Vec<String>,
    pub draft_elements: Vec<String>,
    /// Roles and catalog elements the latest version refers to.
    pub version_roles: Vec<String>,
    pub version_elements: Vec<String>,
}

/// Columns of [`ProcessRow`], selected from `processes p`.
const PROCESS_COLUMNS: &str = "p.id, p.name, p.created_at, p.created_by, p.draft_updated_at,
    p.draft_updated_by, p.owner_role, p.archived_at, p.locked,
    p.draft_roles, p.draft_elements, p.version_roles, p.version_elements,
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
    locked: bool,
) -> Result<ProcessRow, sqlx::Error> {
    sqlx::query(
        "INSERT INTO processes (id, name, owner_role, created_by, usage_known, locked)
         VALUES ($1, $2, $3, $4, true, $5)",
    )
    .bind(id)
    .bind(name)
    .bind(owner_role)
    .bind(user)
    .bind(locked)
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

/// Locks or unlocks a process. Locking is refused while the draft or the latest
/// version lets everyone start or work; then the ids of those elements are
/// returned (ADR 14). The process row is locked, so a deploy cannot slip in.
pub async fn set_locked(
    pool: &PgPool,
    id: Uuid,
    locked: bool,
) -> Result<Result<(), Vec<String>>, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let draft = lock_draft(&mut transaction, id).await?.flatten();
    if locked {
        let latest = latest_version(&mut transaction, id)
            .await?
            .map(|(_, xml)| xml);
        let mut open: Vec<String> = [draft, latest]
            .iter()
            .flatten()
            .flat_map(|xml| flowy_bpmn_model::references(xml).everyone)
            .collect();
        open.sort_unstable();
        open.dedup();
        if !open.is_empty() {
            return Ok(Err(open));
        }
    }
    sqlx::query("UPDATE processes SET locked = $2 WHERE id = $1")
        .bind(id)
        .bind(locked)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(Ok(()))
}

/// Whether the process is locked; call with the row locked, e.g. while deploying.
pub async fn is_locked(connection: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT locked FROM processes WHERE id = $1")
        .bind(id)
        .fetch_one(connection)
        .await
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

/// Saves the draft with what it refers to; returns `false` if the process does not exist.
pub async fn save_draft(
    pool: &PgPool,
    id: Uuid,
    xml: &str,
    user: &str,
    references: &References,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE processes SET draft_xml = $2, draft_updated_at = now(), draft_updated_by = $3,
             draft_roles = $4, draft_elements = $5
         WHERE id = $1",
    )
    .bind(id)
    .bind(xml)
    .bind(user)
    .bind(&references.roles)
    .bind(&references.elements)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Records what the latest version refers to.
pub async fn set_version_usage(
    connection: &mut PgConnection,
    id: Uuid,
    references: &References,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE processes SET version_roles = $2, version_elements = $3 WHERE id = $1")
        .bind(id)
        .bind(&references.roles)
        .bind(&references.elements)
        .execute(connection)
        .await?;
    Ok(())
}

/// Fills the usage columns of processes from before the element catalog.
pub async fn backfill_usage(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let rows: Vec<(Uuid, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT p.id, p.draft_xml,
             (SELECT v.xml FROM versions v WHERE v.process_id = p.id ORDER BY v.number DESC LIMIT 1)
         FROM processes p WHERE NOT p.usage_known",
    )
    .fetch_all(pool)
    .await?;
    let count = rows.len() as u64;
    for (id, draft, version) in rows {
        // An empty document has no references.
        let draft = flowy_bpmn_model::references(draft.as_deref().unwrap_or_default());
        let version = flowy_bpmn_model::references(version.as_deref().unwrap_or_default());
        sqlx::query(
            "UPDATE processes SET draft_roles = $2, draft_elements = $3,
                 version_roles = $4, version_elements = $5, usage_known = true
             WHERE id = $1",
        )
        .bind(id)
        .bind(&draft.roles)
        .bind(&draft.elements)
        .bind(&version.roles)
        .bind(&version.elements)
        .execute(pool)
        .await?;
    }
    Ok(count)
}

#[derive(Debug, FromRow)]
pub struct ElementRow {
    pub key: String,
    pub name: String,
    pub description: String,
    pub fields: sqlx::types::Json<Vec<Field>>,
    pub created_by: String,
    /// Processes (not archived) whose draft or latest version uses the element.
    pub process_count: i64,
}

const ELEMENT_COLUMNS: &str = "e.key, e.name, e.description, e.fields, e.created_by,
    (SELECT count(*) FROM processes p
     WHERE p.archived_at IS NULL
       AND (e.key = ANY(p.draft_elements) OR e.key = ANY(p.version_elements))) AS process_count";

pub async fn list_elements(pool: &PgPool) -> Result<Vec<ElementRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ELEMENT_COLUMNS} FROM elements e ORDER BY lower(e.name), e.key"
    )))
    .fetch_all(pool)
    .await
}

pub async fn find_element(pool: &PgPool, key: &str) -> Result<Option<ElementRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ELEMENT_COLUMNS} FROM elements e WHERE e.key = $1"
    )))
    .bind(key)
    .fetch_optional(pool)
    .await
}

/// Keys of all catalog elements.
pub async fn element_keys(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT key FROM elements ORDER BY key")
        .fetch_all(pool)
        .await
}

/// Adds an element; returns `false` if the key is taken.
pub async fn insert_element(
    pool: &PgPool,
    key: &str,
    name: &str,
    description: &str,
    fields: &[Field],
    user: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO elements (key, name, description, fields, created_by) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (key) DO NOTHING",
    )
    .bind(key)
    .bind(name)
    .bind(description)
    .bind(sqlx::types::Json(fields))
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Changes name, description and fields; `None` keeps the value. Returns `false` if unknown.
pub async fn update_element(
    pool: &PgPool,
    key: &str,
    name: Option<&str>,
    description: Option<&str>,
    fields: Option<&[Field]>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE elements SET name = coalesce($2, name), description = coalesce($3, description),
             fields = coalesce($4, fields)
         WHERE key = $1",
    )
    .bind(key)
    .bind(name)
    .bind(description)
    .bind(fields.map(sqlx::types::Json))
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
