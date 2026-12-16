//! SQL of the Store. Tables live in the `store` schema, set as `search_path`.

use flowy_bpmn_model::References;
use flowy_bpmn_model::durations::Throughput;
use flowy_bpmn_model::fields::{DataField, FieldType};
use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::access::Visibility;
use crate::check::Callable;

#[derive(Debug, Clone, FromRow)]
pub struct ProcessRow {
    pub id: Uuid,
    /// Formed from the name once (issue #98); the store fills it for older
    /// flows when it starts, so the id stands in only until then.
    pub key: String,
    pub name: String,
    /// A few sentences, at most [`DESCRIPTION_MAX`] characters (issue #83).
    pub description: String,
    pub created_at: OffsetDateTime,
    pub created_by: String,
    pub draft_updated_at: Option<OffsetDateTime>,
    pub draft_updated_by: Option<String>,
    pub latest_version: Option<i32>,
    /// Key of the role that owns the process; `None` for processes from before roles.
    pub owner_role: Option<String>,
    pub archived_at: Option<OffsetDateTime>,
    /// `public`, `locked` or `secret` (ADR 14, issue #73); see [`ProcessRow::visibility`].
    pub visibility: String,
    /// Roles and catalog elements the draft refers to.
    pub draft_roles: Vec<String>,
    pub draft_elements: Vec<String>,
    /// Roles and catalog elements the latest version refers to.
    pub version_roles: Vec<String>,
    pub version_elements: Vec<String>,
    /// Data fields the latest version uses; call tasks hand over only these (issue #84).
    pub version_data_fields: Vec<String>,
    /// How long the latest version takes at most (ADR 22).
    pub version_throughput: Option<sqlx::types::Json<Throughput>>,
    /// Role of the start lane of the latest version (issue #143).
    pub version_start_role: Option<String>,
    /// Only documented, never started (issue #153).
    pub documentation_only: bool,
    /// Keys of its tags (issue #60).
    pub tags: Vec<String>,
}

impl ProcessRow {
    pub fn visibility(&self) -> Visibility {
        Visibility::from_db(&self.visibility)
    }
}

/// Columns of [`ProcessRow`], selected from `processes p`.
const PROCESS_COLUMNS: &str =
    "p.id, COALESCE(p.key, p.id::text) AS key, p.name, p.description, p.created_at, p.created_by, p.draft_updated_at,
    p.draft_updated_by, p.owner_role, p.archived_at, p.visibility,
    p.draft_roles, p.draft_elements, p.version_roles, p.version_elements,
    p.version_data_fields, p.version_throughput, p.version_start_role, p.tags, p.documentation_only,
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

/// The XML of the latest version of every flow that is not archived.
pub async fn latest_versions(pool: &PgPool) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT DISTINCT ON (v.process_id) v.process_id, v.xml
         FROM versions v JOIN processes p ON p.id = v.process_id
         WHERE p.archived_at IS NULL
         ORDER BY v.process_id, v.number DESC",
    )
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

/// The process whose key is `key` (issue #98).
pub async fn find_process_by_key(
    pool: &PgPool,
    key: &str,
) -> Result<Option<ProcessRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PROCESS_COLUMNS} FROM processes p WHERE p.key = $1"
    )))
    .bind(key)
    .fetch_optional(pool)
    .await
}

/// How often a new key is tried when another flow took it at the same moment.
const KEY_ATTEMPTS: usize = 5;

pub async fn insert_process(
    pool: &PgPool,
    id: Uuid,
    name: &str,
    owner_role: &str,
    user: &str,
    visibility: Visibility,
) -> Result<ProcessRow, sqlx::Error> {
    for attempt in 1..=KEY_ATTEMPTS {
        let key = free_key(pool, name).await?;
        let inserted = sqlx::query(
            "INSERT INTO processes (id, key, name, owner_role, created_by, usage_known, visibility)
             VALUES ($1, $2, $3, $4, $5, true, $6)",
        )
        .bind(id)
        .bind(&key)
        .bind(name)
        .bind(owner_role)
        .bind(user)
        .bind(visibility.as_str())
        .execute(pool)
        .await;
        match inserted {
            Err(error) if attempt < KEY_ATTEMPTS && is_key_taken(&error) => {}
            other => {
                other?;
                break;
            }
        }
    }
    find_process(pool, id)
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

fn is_key_taken(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|error| error.constraint() == Some("processes_key"))
}

/// The key for a flow called `name`: [`process_key`] of it, followed by the
/// first free number if another flow has that already ("urlaub-2").
///
/// [`process_key`]: flowy_bpmn_model::process_key::process_key
async fn free_key(pool: &PgPool, name: &str) -> Result<String, sqlx::Error> {
    let base = flowy_bpmn_model::process_key::process_key(name);
    let taken: Vec<String> =
        sqlx::query_scalar("SELECT key FROM processes WHERE key = $1 OR key LIKE $1 || '-%'")
            .bind(&base)
            .fetch_all(pool)
            .await?;
    // One more number than keys taken always leaves one free.
    let last = taken.len() + 2;
    Ok(std::iter::once(base.clone())
        .chain((2..=last).map(|number| format!("{base}-{number}")))
        .find(|key| !taken.contains(key))
        .unwrap_or(base))
}

/// Deletes versions nobody needs any more (issue #106, ADR 4): of the versions
/// older than a week the last one of each day stays, older than two weeks the
/// last one of each week, older than four weeks only the last of them all; the
/// newest version of a flow always stays. Days and weeks are counted in UTC.
/// Instances keep running: the engine has its own copy of their version.
pub async fn thin_versions(pool: &PgPool, now: OffsetDateTime) -> Result<u64, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    // Only this transaction may delete versions (migration 20261214000003).
    sqlx::query("SET LOCAL store.thinning = 'on'")
        .execute(&mut *transaction)
        .await?;
    let deleted = sqlx::query(
        "WITH ranked AS (
             SELECT process_id, number,
                    max(number) OVER (PARTITION BY process_id) AS newest,
                    CASE
                        WHEN created_at > $1 - interval '7 days' THEN NULL
                        WHEN created_at > $1 - interval '14 days'
                            THEN 'day ' || to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD')
                        WHEN created_at > $1 - interval '28 days'
                            THEN 'week ' || to_char(created_at AT TIME ZONE 'UTC', 'IYYY-IW')
                        ELSE 'older'
                    END AS period
             FROM versions
         ),
         kept AS (
             SELECT process_id, number FROM ranked WHERE period IS NULL OR number = newest
             UNION
             SELECT process_id, number FROM (
                 SELECT DISTINCT ON (process_id, period) process_id, number
                 FROM ranked WHERE period IS NOT NULL
                 ORDER BY process_id, period, number DESC
             ) last_of_period
         )
         DELETE FROM versions v
         WHERE NOT EXISTS (
             SELECT 1 FROM kept k WHERE k.process_id = v.process_id AND k.number = v.number
         )",
    )
    .bind(now)
    .execute(&mut *transaction)
    .await?
    .rows_affected();
    transaction.commit().await?;
    Ok(deleted)
}

/// Gives flows from before process keys one (issue #98), in the order they
/// were created, and sets it as the process id of their drafts.
pub async fn backfill_keys(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, name FROM processes WHERE key IS NULL ORDER BY created_at, id")
            .fetch_all(pool)
            .await?;
    let count = rows.len() as u64;
    for (id, name) in rows {
        let key = free_key(pool, &name).await?;
        sqlx::query("UPDATE processes SET key = $2 WHERE id = $1")
            .bind(id)
            .bind(&key)
            .execute(pool)
            .await?;
        // Flows from before keys were all started (issue #153 came later).
        set_draft_identity(pool, id, &key, &name, true).await?;
    }
    Ok(count)
}

/// Sets `key` as the process id of the draft and `name` as the name of the
/// process and its pool (issues #98, #110), without counting as an edit; a
/// draft that cannot be read stays as it is.
/// Renames the call tasks in other drafts that still bear the old name of the
/// flow `id` (issue #119); returns how many drafts changed. Versions stay as
/// they are (ADR 4), so the new name is published with the next version.
pub async fn rename_calls(
    pool: &PgPool,
    id: Uuid,
    key: &str,
    old: &str,
    new: &str,
    user: &str,
) -> Result<u64, sqlx::Error> {
    // Only drafts that mention the flow at all need parsing.
    let drafts: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, draft_xml FROM processes
         WHERE draft_xml IS NOT NULL AND archived_at IS NULL
           AND (strpos(draft_xml, $1) > 0 OR strpos(draft_xml, $2) > 0)",
    )
    .bind(key)
    .bind(id.to_string())
    .fetch_all(pool)
    .await?;
    let mut changed = 0;
    for (calling, xml) in drafts {
        let Some(renamed) =
            flowy_bpmn_model::process_key::with_calls_renamed(&xml, id, key, old, new)
        else {
            continue;
        };
        // Only if nobody saved the draft in between; then the next save names it.
        let result = sqlx::query(
            "UPDATE processes SET draft_xml = $3, draft_updated_at = now(), draft_updated_by = $4
             WHERE id = $1 AND draft_xml = $2",
        )
        .bind(calling)
        .bind(&xml)
        .bind(renamed)
        .bind(user)
        .execute(pool)
        .await?;
        changed += result.rows_affected();
    }
    Ok(changed)
}

pub async fn set_draft_identity(
    pool: &PgPool,
    id: Uuid,
    key: &str,
    name: &str,
    executable: bool,
) -> Result<(), sqlx::Error> {
    let draft: Option<String> = sqlx::query_scalar("SELECT draft_xml FROM processes WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .flatten();
    let Some(changed) = draft.as_deref().and_then(|xml| {
        flowy_bpmn_model::process_key::with_flow_identity(xml, key, name, executable)
    }) else {
        return Ok(());
    };
    if Some(&changed) != draft.as_ref() {
        sqlx::query("UPDATE processes SET draft_xml = $2 WHERE id = $1")
            .bind(id)
            .bind(changed)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Only documents the flow, or lets it be started again (issue #153).
pub async fn set_documentation_only(
    pool: &PgPool,
    id: Uuid,
    only: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE processes SET documentation_only = $2 WHERE id = $1")
        .bind(id)
        .bind(only)
        .execute(pool)
        .await?;
    Ok(())
}

/// Changes name and owner role; `None` keeps the current value.
pub async fn update_process(
    pool: &PgPool,
    id: Uuid,
    name: Option<&str>,
    owner_role: Option<&str>,
    tags: Option<&[String]>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE processes SET name = coalesce($2, name), owner_role = coalesce($3, owner_role),
             tags = coalesce($4, tags)
         WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(owner_role)
    .bind(tags)
    .execute(pool)
    .await?;
    Ok(())
}

/// Sets how visible a process is. Anything but public is refused while the
/// draft or the latest version lets everyone start or work; then the ids of
/// those elements are returned (ADR 14). The process row is locked, so a
/// deploy cannot slip in.
pub async fn set_visibility(
    pool: &PgPool,
    id: Uuid,
    visibility: Visibility,
) -> Result<Result<(), Vec<String>>, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let draft = lock_draft(&mut transaction, id).await?.flatten();
    if visibility.is_closed() {
        let latest = latest_version(&mut transaction, id)
            .await?
            .map(|(_, xml, _)| xml);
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
    sqlx::query("UPDATE processes SET visibility = $2 WHERE id = $1")
        .bind(id)
        .bind(visibility.as_str())
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(Ok(()))
}

/// How visible the process is; call with the row locked, e.g. while deploying.
pub async fn visibility(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Visibility, sqlx::Error> {
    let name: String = sqlx::query_scalar("SELECT visibility FROM processes WHERE id = $1")
        .bind(id)
        .fetch_one(connection)
        .await?;
    Ok(Visibility::from_db(&name))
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

/// How long a description may be: two or three sentences.
pub const DESCRIPTION_MAX: usize = 300;

pub async fn set_description(
    pool: &PgPool,
    id: Uuid,
    description: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE processes SET description = $2 WHERE id = $1")
        .bind(id)
        .bind(description)
        .execute(pool)
        .await?;
    Ok(())
}

/// Throws the draft away: it becomes the latest version again, with what that
/// refers to (issue #83). Returns `false` if there is no version to go back to.
pub async fn discard_draft(pool: &PgPool, id: Uuid, user: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE processes p SET draft_xml = v.xml, draft_updated_at = now(), draft_updated_by = $2,
             draft_roles = p.version_roles, draft_elements = p.version_elements,
             draft_data_fields = p.version_data_fields
         FROM (SELECT xml FROM versions WHERE process_id = $1 ORDER BY number DESC LIMIT 1) v
         WHERE p.id = $1",
    )
    .bind(id)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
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
             draft_roles = $4, draft_elements = $5, draft_data_fields = $6
         WHERE id = $1",
    )
    .bind(id)
    .bind(xml)
    .bind(user)
    .bind(&references.roles)
    .bind(&references.elements)
    .bind(&references.data_fields)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// What the latest version refers to, how long it takes (ADR 22) and who
/// may start it (issue #143).
pub struct VersionUsage<'a> {
    pub references: &'a References,
    pub throughput: Option<Throughput>,
    pub start_role: &'a str,
}

/// Records [`VersionUsage`] of the latest version.
pub async fn set_version_usage(
    connection: &mut PgConnection,
    id: Uuid,
    usage: &VersionUsage<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE processes SET version_roles = $2, version_elements = $3, version_data_fields = $4,
             version_throughput = $5, version_start_role = $6
         WHERE id = $1",
    )
    .bind(id)
    .bind(&usage.references.roles)
    .bind(&usage.references.elements)
    .bind(&usage.references.data_fields)
    .bind(usage.throughput.map(sqlx::types::Json))
    .bind(usage.start_role)
    .execute(connection)
    .await?;
    Ok(())
}

/// Records who may start the latest version of processes deployed before it
/// was kept (issue #143). A version that no longer parses is left out and
/// logged; the editor then offers its start to everyone, as before.
pub async fn backfill_start_roles(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT p.id, v.xml FROM processes p
         JOIN LATERAL (SELECT xml FROM versions WHERE process_id = p.id ORDER BY number DESC LIMIT 1) v ON true
         WHERE p.version_start_role IS NULL",
    )
    .fetch_all(pool)
    .await?;
    let mut filled = 0;
    for (id, xml) in rows {
        let Ok(model) = flowy_bpmn_model::parse(&xml) else {
            tracing::warn!(process = %id, "latest version does not parse; start role left unknown");
            continue;
        };
        sqlx::query("UPDATE processes SET version_start_role = $2 WHERE id = $1")
            .bind(id)
            .bind(model.start_role())
            .execute(pool)
            .await?;
        filled += 1;
    }
    Ok(filled)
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
                 version_roles = $4, version_elements = $5,
                 draft_data_fields = $6, version_data_fields = $7, usage_known = true
             WHERE id = $1",
        )
        .bind(id)
        .bind(&draft.roles)
        .bind(&draft.elements)
        .bind(&version.roles)
        .bind(&version.elements)
        .bind(&draft.data_fields)
        .bind(&version.data_fields)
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
    pub created_by: String,
    /// In the trash since then (issue #66).
    pub deleted_at: Option<OffsetDateTime>,
    /// Processes (not archived) whose draft or latest version uses the element.
    pub process_count: i64,
}

const ELEMENT_COLUMNS: &str = "e.key, e.name, e.description, e.created_by, e.deleted_at,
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

/// A tag of the catalog (issue #60).
#[derive(Debug, FromRow)]
pub struct TagRow {
    pub key: String,
    pub name: String,
    /// In the trash since then (issue #66).
    pub deleted_at: Option<OffsetDateTime>,
    /// Processes (not archived) with the tag.
    pub process_count: i64,
}

const TAG_COLUMNS: &str = "t.key, t.name, t.deleted_at,
    (SELECT count(*) FROM processes p
     WHERE p.archived_at IS NULL AND t.key = ANY(p.tags)) AS process_count";

pub async fn list_tags(pool: &PgPool) -> Result<Vec<TagRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TAG_COLUMNS} FROM tags t ORDER BY lower(t.name), t.key"
    )))
    .fetch_all(pool)
    .await
}

pub async fn find_tag(pool: &PgPool, key: &str) -> Result<Option<TagRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TAG_COLUMNS} FROM tags t WHERE t.key = $1"
    )))
    .bind(key)
    .fetch_optional(pool)
    .await
}

/// Adds a tag; returns `false` if the key is taken.
pub async fn insert_tag(
    pool: &PgPool,
    key: &str,
    name: &str,
    user: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO tags (key, name, created_by) VALUES ($1, $2, $3) ON CONFLICT (key) DO NOTHING",
    )
    .bind(key)
    .bind(name)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Renames a tag; returns `false` if unknown.
pub async fn rename_tag(pool: &PgPool, key: &str, name: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE tags SET name = $2 WHERE key = $1")
        .bind(key)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn tag_keys(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT key FROM tags ORDER BY key")
        .fetch_all(pool)
        .await
}

/// The whole data field catalog, deleted fields included: they keep working.
pub async fn data_field_catalog(pool: &PgPool) -> Result<Vec<DataField>, sqlx::Error> {
    let mut connection = pool.acquire().await?;
    data_field_definitions(&mut connection).await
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
    user: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO elements (key, name, description, created_by) VALUES ($1, $2, $3, $4)
         ON CONFLICT (key) DO NOTHING",
    )
    .bind(key)
    .bind(name)
    .bind(description)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Changes name and description; `None` keeps the value. Returns `false` if unknown.
pub async fn update_element(
    pool: &PgPool,
    key: &str,
    name: Option<&str>,
    description: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE elements SET name = coalesce($2, name), description = coalesce($3, description)
         WHERE key = $1",
    )
    .bind(key)
    .bind(name)
    .bind(description)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// A data field of the catalog (ADR 16).
#[derive(Debug, FromRow)]
pub struct DataFieldRow {
    pub key: String,
    pub label: String,
    #[sqlx(rename = "type")]
    pub field_type: String,
    pub options: sqlx::types::Json<Vec<String>>,
    pub created_by: String,
    /// In the trash since then (issue #66).
    pub deleted_at: Option<OffsetDateTime>,
    /// Processes (not archived) whose draft or latest version uses the field.
    pub process_count: i64,
}

impl DataFieldRow {
    /// The definition, as the model crate knows it.
    #[must_use]
    pub fn definition(&self) -> DataField {
        DataField {
            key: self.key.clone(),
            label: self.label.clone(),
            field_type: field_type_of(&self.field_type),
            options: self.options.0.clone(),
        }
    }
}

/// The stored type name back as [`FieldType`]; the Store writes only valid ones.
fn field_type_of(name: &str) -> FieldType {
    [
        FieldType::Text,
        FieldType::LongText,
        FieldType::Number,
        FieldType::Amount,
        FieldType::Date,
        FieldType::Choice,
        FieldType::YesNo,
    ]
    .into_iter()
    .find(|field_type| field_type.as_str() == name)
    .unwrap_or(FieldType::Text)
}

const DATA_FIELD_COLUMNS: &str = "f.key, f.label, f.type, f.options, f.created_by, f.deleted_at,
    (SELECT count(*) FROM processes p
     WHERE p.archived_at IS NULL
       AND (f.key = ANY(p.draft_data_fields) OR f.key = ANY(p.version_data_fields))) AS process_count";

pub async fn list_data_fields(pool: &PgPool) -> Result<Vec<DataFieldRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DATA_FIELD_COLUMNS} FROM data_fields f ORDER BY lower(f.label), f.key"
    )))
    .fetch_all(pool)
    .await
}

pub async fn find_data_field(
    pool: &PgPool,
    key: &str,
) -> Result<Option<DataFieldRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DATA_FIELD_COLUMNS} FROM data_fields f WHERE f.key = $1"
    )))
    .bind(key)
    .fetch_optional(pool)
    .await
}

/// Adds a data field; returns `false` if the key is taken.
pub async fn insert_data_field(
    pool: &PgPool,
    field: &DataField,
    user: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO data_fields (key, label, type, options, created_by) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (key) DO NOTHING",
    )
    .bind(&field.key)
    .bind(&field.label)
    .bind(field.field_type.as_str())
    .bind(sqlx::types::Json(&field.options))
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Changes label and options; the key and the type stay.
pub async fn update_data_field(pool: &PgPool, field: &DataField) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE data_fields SET label = $2, options = $3 WHERE key = $1")
        .bind(&field.key)
        .bind(&field.label)
        .bind(sqlx::types::Json(&field.options))
        .execute(pool)
        .await?;
    Ok(())
}

/// Definitions of all data fields, by key, to check and copy into versions.
pub async fn data_field_definitions(
    connection: &mut PgConnection,
) -> Result<Vec<DataField>, sqlx::Error> {
    let rows: Vec<DataFieldRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DATA_FIELD_COLUMNS} FROM data_fields f ORDER BY f.key"
    )))
    .fetch_all(connection)
    .await?;
    Ok(rows.iter().map(DataFieldRow::definition).collect())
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
/// Number, XML and data field definitions of the latest version.
pub async fn latest_version(
    connection: &mut PgConnection,
    process_id: Uuid,
) -> Result<Option<(i32, String, sqlx::types::Json<Vec<DataField>>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number, xml, data_fields FROM versions WHERE process_id = $1
         ORDER BY number DESC LIMIT 1",
    )
    .bind(process_id)
    .fetch_optional(connection)
    .await
}

/// How long a working day was when a version was deployed (issue #151).
pub async fn day_minutes(
    connection: &mut PgConnection,
    process_id: Uuid,
    number: i32,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("SELECT day_minutes FROM versions WHERE process_id = $1 AND number = $2")
        .bind(process_id)
        .bind(number)
        .fetch_one(connection)
        .await
}

pub async fn insert_version(
    connection: &mut PgConnection,
    process_id: Uuid,
    number: i32,
    xml: &str,
    data_fields: &[DataField],
    user: &str,
    day_minutes: u32,
) -> Result<VersionRow, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO versions (process_id, number, xml, data_fields, created_by, day_minutes)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING process_id, number, xml, created_at, created_by",
    )
    .bind(process_id)
    .bind(number)
    .bind(xml)
    .bind(sqlx::types::Json(data_fields))
    .bind(user)
    .bind(i32::try_from(day_minutes).unwrap_or(i32::MAX))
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

/// Stores the diagram of a version, replacing an earlier one (ADR 25).
pub async fn save_diagram(
    pool: &PgPool,
    process_id: Uuid,
    number: i32,
    svg: &str,
    by: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO version_diagrams (process_id, number, svg, created_by)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (process_id, number)
         DO UPDATE SET svg = EXCLUDED.svg, created_at = now(), created_by = EXCLUDED.created_by",
    )
    .bind(process_id)
    .bind(number)
    .bind(svg)
    .bind(by)
    .execute(pool)
    .await?;
    Ok(())
}

/// The diagram of a version, if the editor sent one.
pub async fn find_diagram(
    pool: &PgPool,
    process_id: Uuid,
    number: i32,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT svg FROM version_diagrams WHERE process_id = $1 AND number = $2")
        .bind(process_id)
        .bind(number)
        .fetch_optional(pool)
        .await
}

/// What the exporter needs to know about a flow that is not deleted (ADR 25).
#[derive(Debug, sqlx::FromRow)]
pub struct ExportRow {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub visibility: String,
    pub description: String,
    pub owner_role: Option<String>,
    pub tag_names: Vec<String>,
    pub version: Option<i32>,
    pub version_at: Option<OffsetDateTime>,
    pub throughput: Option<sqlx::types::Json<Throughput>>,
    pub has_diagram: bool,
    /// Only documented, never started (issue #153).
    pub documentation_only: bool,
    /// Changes whenever anything the documentation shows changes.
    pub revision: String,
}

/// Every flow that is not deleted, with its newest version, for the exporter.
pub async fn export_rows(pool: &PgPool) -> Result<Vec<ExportRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id, COALESCE(p.key, p.id::text) AS key, p.name, p.visibility, p.description, p.owner_role,
                t.names AS tag_names, v.number AS version, v.created_at AS version_at,
                p.version_throughput AS throughput, d.created_at IS NOT NULL AS has_diagram,
                p.documentation_only,
                md5(concat_ws('|', p.key, p.name, p.visibility, p.description, p.owner_role,
                              t.names::text, v.number, d.created_at, p.documentation_only)) AS revision
         FROM processes p
         CROSS JOIN LATERAL (
             SELECT coalesce(array_agg(tags.name ORDER BY tags.name), '{}') AS names
             FROM tags WHERE tags.key = ANY (p.tags)
         ) t
         LEFT JOIN LATERAL (
             SELECT number, created_at FROM versions
             WHERE process_id = p.id ORDER BY number DESC LIMIT 1
         ) v ON true
         LEFT JOIN version_diagrams d ON d.process_id = p.id AND d.number = v.number
         WHERE p.archived_at IS NULL
         ORDER BY lower(p.name), p.id",
    )
    .fetch_all(pool)
    .await
}

/// A catalog whose entries can be deleted (issue #66).
#[derive(Debug, Clone, Copy)]
pub enum Catalog {
    Elements,
    DataFields,
    Tags,
}

impl Catalog {
    fn table(self) -> &'static str {
        match self {
            Self::Elements => "elements",
            Self::DataFields => "data_fields",
            Self::Tags => "tags",
        }
    }

    /// Whether a process that is not archived uses the entry `e.key`.
    fn in_use(self) -> &'static str {
        match self {
            Self::Elements => {
                "EXISTS (SELECT 1 FROM processes p WHERE p.archived_at IS NULL
                     AND (e.key = ANY(p.draft_elements) OR e.key = ANY(p.version_elements)))"
            }
            Self::DataFields => {
                "EXISTS (SELECT 1 FROM processes p WHERE p.archived_at IS NULL
                     AND (e.key = ANY(p.draft_data_fields) OR e.key = ANY(p.version_data_fields)))"
            }
            Self::Tags => {
                "EXISTS (SELECT 1 FROM processes p WHERE p.archived_at IS NULL AND e.key = ANY(p.tags))"
            }
        }
    }
}

/// How long a deleted entry can be restored (issue #66).
pub const TRASH_DAYS: i32 = 7;

/// Moves an entry to the trash; `false` if unknown or there already.
pub async fn delete_entry(
    pool: &PgPool,
    catalog: Catalog,
    key: &str,
    user: &str,
) -> Result<bool, sqlx::Error> {
    let table = catalog.table();
    let result = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {table} SET deleted_at = now(), deleted_by = $2 WHERE key = $1 AND deleted_at IS NULL"
    )))
    .bind(key)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Takes an entry out of the trash; `false` if it is not there.
pub async fn restore_entry(
    pool: &PgPool,
    catalog: Catalog,
    key: &str,
) -> Result<bool, sqlx::Error> {
    let table = catalog.table();
    let result = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {table} SET deleted_at = NULL, deleted_by = NULL WHERE key = $1 AND deleted_at IS NOT NULL"
    )))
    .bind(key)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Removes entries that were in the trash longer than [`TRASH_DAYS`] and that
/// no flow uses any more; entries still in use wait until they are free.
/// A removed tag also leaves archived processes. Returns how many were removed.
pub async fn purge_deleted(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let mut removed = 0;
    for catalog in [Catalog::Elements, Catalog::DataFields, Catalog::Tags] {
        let table = catalog.table();
        let in_use = catalog.in_use();
        let mut transaction = pool.begin().await?;
        let keys: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} e
             WHERE e.deleted_at < now() - make_interval(days => $1) AND NOT {in_use}
             RETURNING e.key"
        )))
        .bind(TRASH_DAYS)
        .fetch_all(&mut *transaction)
        .await?;
        if matches!(catalog, Catalog::Tags) && !keys.is_empty() {
            sqlx::query(
                "UPDATE processes SET tags = ARRAY(SELECT t FROM unnest(tags) t WHERE NOT t = ANY($1))
                 WHERE tags && $1",
            )
            .bind(&keys)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        removed += keys.len() as u64;
    }
    Ok(removed)
}

/// Keys of the deleted entries of a catalog, for hints when checking a draft.
pub async fn deleted_keys(pool: &PgPool, catalog: Catalog) -> Result<Vec<String>, sqlx::Error> {
    let table = catalog.table();
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT key FROM {table} WHERE deleted_at IS NOT NULL ORDER BY key"
    )))
    .fetch_all(pool)
    .await
}

/// A credential without its value (ADR 18).
#[derive(Debug, FromRow)]
pub struct CredentialRow {
    pub key: String,
    pub name: String,
    pub updated_at: OffsetDateTime,
}

pub async fn list_credentials(pool: &PgPool) -> Result<Vec<CredentialRow>, sqlx::Error> {
    sqlx::query_as("SELECT key, name, updated_at FROM credentials ORDER BY lower(name), key")
        .fetch_all(pool)
        .await
}

pub async fn credential_keys(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT key FROM credentials ORDER BY key")
        .fetch_all(pool)
        .await
}

/// Adds a credential; `false` if the key is taken.
pub async fn insert_credential(
    pool: &PgPool,
    key: &str,
    name: &str,
    value: &str,
    user: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO credentials (key, name, value, created_by) VALUES ($1, $2, $3, $4)
         ON CONFLICT (key) DO NOTHING",
    )
    .bind(key)
    .bind(name)
    .bind(value)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Renames a credential or replaces its value; `false` if unknown.
pub async fn update_credential(
    pool: &PgPool,
    key: &str,
    name: Option<&str>,
    value: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE credentials SET name = coalesce($2, name), value = coalesce($3, value), updated_at = now()
         WHERE key = $1",
    )
    .bind(key)
    .bind(name)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete_credential(pool: &PgPool, key: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM credentials WHERE key = $1")
        .bind(key)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// The value, for the engine only.
pub async fn credential_value(pool: &PgPool, key: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT value FROM credentials WHERE key = $1")
        .bind(key)
        .fetch_optional(pool)
        .await
}

/// Processes (not archived) that own a role or use it in a lane of the draft
/// or the latest version, by name (issue #69).
pub async fn processes_using_role(
    pool: &PgPool,
    key: &str,
) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name FROM processes
         WHERE archived_at IS NULL
           AND (owner_role = $1 OR $1 = ANY(draft_roles) OR $1 = ANY(version_roles))
         ORDER BY lower(name), id",
    )
    .bind(key)
    .fetch_all(pool)
    .await
}

/// Flows a call task may start: not archived, not secret (issue #73), with at
/// least one version (ADR 19),
/// and the data fields of their newest version (issue #72).
pub async fn callable_processes(pool: &PgPool) -> Result<Vec<Callable>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id, COALESCE(p.key, p.id::text) AS key, p.version_data_fields AS fields,
             p.version_throughput AS throughput
         FROM processes p
         WHERE p.archived_at IS NULL AND p.visibility <> 'secret' AND NOT p.documentation_only
           AND EXISTS (SELECT 1 FROM versions v WHERE v.process_id = p.id)",
    )
    .fetch_all(pool)
    .await
}
