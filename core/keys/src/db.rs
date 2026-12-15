//! Storage of API keys in the schema `keys`.

use sqlx::PgPool;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

/// A stored key, without its hash.
#[derive(Debug, sqlx::FromRow)]
pub struct KeyRow {
    pub id: Uuid,
    pub prefix: String,
    pub name: String,
    pub scopes: Vec<String>,
    pub owner_id: String,
    pub owner_name: Option<String>,
    pub created_at: OffsetDateTime,
    pub expires_on: Option<Date>,
    pub last_used_at: Option<OffsetDateTime>,
}

/// The owner and scopes of a valid key.
#[derive(Debug, sqlx::FromRow)]
pub struct Holder {
    pub owner_id: String,
    pub owner_email: Option<String>,
    pub owner_name: Option<String>,
    pub scopes: Vec<String>,
}

/// What is stored of a new key.
pub struct NewKey<'a> {
    pub id: Uuid,
    pub hash: &'a [u8],
    pub prefix: &'a str,
    pub name: &'a str,
    pub scopes: &'a [String],
    pub owner_id: &'a str,
    pub owner_email: Option<&'a str>,
    pub owner_name: Option<&'a str>,
    pub expires_on: Option<Date>,
}

const COLUMNS: &str =
    "id, prefix, name, scopes, owner_id, owner_name, created_at, expires_on, last_used_at";

pub async fn insert(pool: &PgPool, key: &NewKey<'_>) -> Result<KeyRow, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO api_keys (id, hash, prefix, name, scopes, owner_id, owner_email, owner_name, expires_on)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING {COLUMNS}"
    )))
    .bind(key.id)
    .bind(key.hash)
    .bind(key.prefix)
    .bind(key.name)
    .bind(key.scopes)
    .bind(key.owner_id)
    .bind(key.owner_email)
    .bind(key.owner_name)
    .bind(key.expires_on)
    .fetch_one(pool)
    .await
}

/// Keys of one owner, or of everyone with `None`, newest first.
pub async fn list(pool: &PgPool, owner_id: Option<&str>) -> Result<Vec<KeyRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM api_keys
         WHERE $1::text IS NULL OR owner_id = $1
         ORDER BY created_at DESC, id"
    )))
    .bind(owner_id)
    .fetch_all(pool)
    .await
}

pub async fn count_of(pool: &PgPool, owner_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM api_keys WHERE owner_id = $1")
        .bind(owner_id)
        .fetch_one(pool)
        .await
}

pub async fn find(pool: &PgPool, id: Uuid) -> Result<Option<KeyRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM api_keys WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

pub async fn rename(pool: &PgPool, id: Uuid, name: &str) -> Result<KeyRow, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE api_keys SET name = $2 WHERE id = $1 RETURNING {COLUMNS}"
    )))
    .bind(id)
    .bind(name)
    .fetch_one(pool)
    .await
}

/// Revokes a key: it is gone for good.
pub async fn delete(pool: &PgPool, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM api_keys WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The holder of the key with this hash if it has not expired, noting its use
/// at most once a minute.
pub async fn use_key(pool: &PgPool, hash: &[u8]) -> Result<Option<Holder>, sqlx::Error> {
    let holder: Option<Holder> = sqlx::query_as(
        "SELECT owner_id, owner_email, owner_name, scopes FROM api_keys
         WHERE hash = $1 AND (expires_on IS NULL OR expires_on >= current_date)",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await?;
    if holder.is_some() {
        sqlx::query(
            "UPDATE api_keys SET last_used_at = now()
             WHERE hash = $1 AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')",
        )
        .bind(hash)
        .execute(pool)
        .await?;
    }
    Ok(holder)
}

/// Today in the database, which decides when keys expire.
pub async fn today(pool: &PgPool) -> Result<Date, sqlx::Error> {
    sqlx::query_scalar("SELECT current_date")
        .fetch_one(pool)
        .await
}
