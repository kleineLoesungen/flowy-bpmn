//! SQL of the directory. Tables live in the `directory` schema, set as `search_path`.

use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;

#[derive(Debug, FromRow)]
pub struct UserRow {
    pub id: String,
    pub email: Option<String>,
    pub name: Option<String>,
    pub first_seen_at: OffsetDateTime,
    pub last_seen_at: OffsetDateTime,
    /// Keys of the user's roles, without `everyone`.
    pub roles: Vec<String>,
}

#[derive(Debug, FromRow)]
pub struct RoleRow {
    pub key: String,
    pub name: String,
    pub member_count: i64,
}

/// Records the caller, or refreshes e-mail, name and last visit.
///
/// Writes at most every five minutes per user unless e-mail or name changed, and
/// keeps known values when a request carries none (API key requests).
pub async fn touch_user(
    pool: &PgPool,
    id: &str,
    email: Option<&str>,
    name: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO users (id, email, name) VALUES ($1, $2, $3)
         ON CONFLICT (id) DO UPDATE SET
             email = coalesce(excluded.email, users.email),
             name = coalesce(excluded.name, users.name),
             last_seen_at = now()
         WHERE users.last_seen_at < now() - interval '5 minutes'
            OR users.email IS DISTINCT FROM coalesce(excluded.email, users.email)
            OR users.name IS DISTINCT FROM coalesce(excluded.name, users.name)",
    )
    .bind(id)
    .bind(email)
    .bind(name)
    .execute(pool)
    .await?;
    Ok(())
}

/// Keys of the roles of a user, sorted.
pub async fn role_keys_of(pool: &PgPool, user_id: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT role_key FROM memberships WHERE user_id = $1 ORDER BY role_key")
        .bind(user_id)
        .fetch_all(pool)
        .await
}

pub async fn list_roles(pool: &PgPool) -> Result<Vec<RoleRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.key, r.name, count(m.user_id) AS member_count
         FROM roles r LEFT JOIN memberships m ON m.role_key = r.key
         GROUP BY r.key, r.name
         ORDER BY lower(r.name), r.key",
    )
    .fetch_all(pool)
    .await
}

pub async fn find_role(pool: &PgPool, key: &str) -> Result<Option<RoleRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.key, r.name, count(m.user_id) AS member_count
         FROM roles r LEFT JOIN memberships m ON m.role_key = r.key
         WHERE r.key = $1
         GROUP BY r.key, r.name",
    )
    .bind(key)
    .fetch_optional(pool)
    .await
}

/// Creates a role; returns `None` if the key is taken.
pub async fn insert_role(
    pool: &PgPool,
    key: &str,
    name: &str,
    user: &str,
) -> Result<Option<RoleRow>, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO roles (key, name, created_by) VALUES ($1, $2, $3)
         ON CONFLICT (key) DO NOTHING
         RETURNING key, name, 0::bigint AS member_count",
    )
    .bind(key)
    .bind(name)
    .bind(user)
    .fetch_optional(pool)
    .await
}

/// Renames a role; returns `false` if it does not exist.
pub async fn rename_role(pool: &PgPool, key: &str, name: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE roles SET name = $2 WHERE key = $1")
        .bind(key)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Keys from `keys` that are not existing roles.
pub async fn unknown_roles(pool: &PgPool, keys: &[String]) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT k FROM unnest($1::text[]) AS k WHERE NOT EXISTS (SELECT 1 FROM roles WHERE key = k)
         ORDER BY k",
    )
    .bind(keys)
    .fetch_all(pool)
    .await
}

const USER_COLUMNS: &str = "u.id, u.email, u.name, u.first_seen_at, u.last_seen_at,
    coalesce(array_agg(m.role_key ORDER BY m.role_key) FILTER (WHERE m.role_key IS NOT NULL),
             '{}') AS roles";

pub async fn list_users(pool: &PgPool) -> Result<Vec<UserRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {USER_COLUMNS}
         FROM users u LEFT JOIN memberships m ON m.user_id = u.id
         GROUP BY u.id
         ORDER BY lower(coalesce(u.name, u.email, u.id)), u.id"
    )))
    .fetch_all(pool)
    .await
}

pub async fn find_user(pool: &PgPool, id: &str) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {USER_COLUMNS}
         FROM users u LEFT JOIN memberships m ON m.user_id = u.id
         WHERE u.id = $1
         GROUP BY u.id"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Replaces the roles of a user; returns `false` if the user does not exist.
pub async fn set_roles(
    pool: &PgPool,
    user_id: &str,
    role_keys: &[String],
    changed_by: &str,
) -> Result<bool, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let exists: Option<String> =
        sqlx::query_scalar("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .fetch_optional(&mut *transaction)
            .await?;
    if exists.is_none() {
        return Ok(false);
    }
    sqlx::query("DELETE FROM memberships WHERE user_id = $1 AND NOT (role_key = ANY($2))")
        .bind(user_id)
        .bind(role_keys)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "INSERT INTO memberships (user_id, role_key, created_by)
         SELECT $1, k, $3 FROM unnest($2::text[]) AS k
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(role_keys)
    .bind(changed_by)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(true)
}
