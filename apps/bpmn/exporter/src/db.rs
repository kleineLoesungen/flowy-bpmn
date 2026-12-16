//! Storage of export targets and what each holds, in the schema `exporter`.

use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TargetRow {
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub enabled: bool,
    pub settings: Json<serde_json::Value>,
    pub state: Json<serde_json::Value>,
    pub created_at: OffsetDateTime,
    pub refresh: bool,
    pub last_run_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
    /// Flows the target holds now.
    pub exported: i64,
    /// Flows whose last export failed.
    pub failed: i64,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ExportedRow {
    pub process_id: Uuid,
    pub remote_id: Option<String>,
    pub revision: Option<String>,
    pub shown: Option<String>,
    pub exported_at: Option<OffsetDateTime>,
    pub error: Option<String>,
}

const TARGET_COLUMNS: &str = "t.id, t.kind, t.name, t.enabled, t.settings, t.state, t.created_at,
    t.refresh, t.last_run_at, t.last_error,
    (SELECT count(*) FROM exported e WHERE e.target_id = t.id AND e.remote_id IS NOT NULL) AS exported,
    (SELECT count(*) FROM exported e WHERE e.target_id = t.id AND e.error IS NOT NULL) AS failed";

pub async fn list_targets(pool: &PgPool) -> Result<Vec<TargetRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TARGET_COLUMNS} FROM targets t ORDER BY t.created_at, t.id"
    )))
    .fetch_all(pool)
    .await
}

pub async fn find_target(pool: &PgPool, id: Uuid) -> Result<Option<TargetRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {TARGET_COLUMNS} FROM targets t WHERE t.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

pub async fn insert_target(
    pool: &PgPool,
    id: Uuid,
    kind: &str,
    name: &str,
    settings: &serde_json::Value,
    by: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO targets (id, kind, name, settings, created_by) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(kind)
    .bind(name)
    .bind(Json(settings))
    .bind(by)
    .execute(pool)
    .await?;
    Ok(())
}

/// New settings of a target, if any.
pub enum SettingsChange {
    None,
    /// The target still writes to the same place, e.g. a database with a new name.
    SamePlace(serde_json::Value),
    /// The target starts over somewhere else.
    NewPlace(serde_json::Value),
}

/// Changes name and switch; new settings start over in a new place, so what
/// was exported is forgotten (it stays in the old place). Settings for the
/// same place keep what was exported.
pub async fn update_target(
    pool: &PgPool,
    id: Uuid,
    name: &str,
    enabled: bool,
    change: &SettingsChange,
) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query("UPDATE targets SET name = $2, enabled = $3 WHERE id = $1")
        .bind(id)
        .bind(name)
        .bind(enabled)
        .execute(&mut *transaction)
        .await?;
    if let SettingsChange::SamePlace(settings) = change {
        sqlx::query("UPDATE targets SET settings = $2 WHERE id = $1")
            .bind(id)
            .bind(Json(settings))
            .execute(&mut *transaction)
            .await?;
    }
    if let SettingsChange::NewPlace(settings) = change {
        sqlx::query(
            "UPDATE targets SET settings = $2, state = '{}', last_error = NULL WHERE id = $1",
        )
        .bind(id)
        .bind(Json(settings))
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM exported WHERE target_id = $1")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await
}

pub async fn delete_target(pool: &PgPool, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM targets WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// "Alles neu": every flow is written again at the next round.
pub async fn request_refresh(pool: &PgPool, id: Uuid) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query("UPDATE targets SET refresh = true WHERE id = $1")
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("UPDATE exported SET revision = NULL WHERE target_id = $1")
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await
}

pub async fn save_state(
    pool: &PgPool,
    id: Uuid,
    state: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE targets SET state = $2 WHERE id = $1")
        .bind(id)
        .bind(Json(state))
        .execute(pool)
        .await?;
    Ok(())
}

/// Notes the end of a round for a target, with what failed for it as a whole.
pub async fn finish_round(pool: &PgPool, id: Uuid, error: Option<&str>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE targets SET last_run_at = now(), last_error = $2,
                refresh = CASE WHEN $2::text IS NULL THEN false ELSE refresh END
         WHERE id = $1",
    )
    .bind(id)
    .bind(error)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_exported(pool: &PgPool, target: Uuid) -> Result<Vec<ExportedRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT process_id, remote_id, revision, shown, exported_at, error
         FROM exported WHERE target_id = $1 ORDER BY process_id",
    )
    .bind(target)
    .fetch_all(pool)
    .await
}

pub async fn save_exported(
    pool: &PgPool,
    target: Uuid,
    process: Uuid,
    remote: &str,
    revision: &str,
    shown: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO exported (target_id, process_id, remote_id, revision, shown, exported_at, error)
         VALUES ($1, $2, $3, $4, $5, now(), NULL)
         ON CONFLICT (target_id, process_id) DO UPDATE
         SET remote_id = EXCLUDED.remote_id, revision = EXCLUDED.revision, shown = EXCLUDED.shown,
             exported_at = now(), error = NULL",
    )
    .bind(target)
    .bind(process)
    .bind(remote)
    .bind(revision)
    .bind(shown)
    .execute(pool)
    .await?;
    Ok(())
}

/// Keeps why a flow could not be exported; it is tried again at the next round.
pub async fn save_error(
    pool: &PgPool,
    target: Uuid,
    process: Uuid,
    error: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO exported (target_id, process_id, error) VALUES ($1, $2, $3)
         ON CONFLICT (target_id, process_id) DO UPDATE SET error = EXCLUDED.error",
    )
    .bind(target)
    .bind(process)
    .bind(error)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn forget_exported(
    pool: &PgPool,
    target: Uuid,
    process: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM exported WHERE target_id = $1 AND process_id = $2")
        .bind(target)
        .bind(process)
        .execute(pool)
        .await?;
    Ok(())
}
