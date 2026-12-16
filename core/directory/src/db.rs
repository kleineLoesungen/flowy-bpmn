//! SQL of the directory. Tables live in the `directory` schema, set as `search_path`.

use flowy_runtime::Language;
use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, FromRow)]
pub struct UserRow {
    pub id: String,
    pub email: Option<String>,
    pub name: Option<String>,
    pub first_seen_at: OffsetDateTime,
    pub last_seen_at: OffsetDateTime,
    /// Keys of the user's roles, without `everyone`.
    pub roles: Vec<String>,
    pub supervisor_id: Option<String>,
    /// The language the person picked (issue #78); `None` follows the browser.
    pub language: Option<String>,
    /// The language their browser prefers, as at the last browser sign-in.
    pub browser_language: Option<String>,
}

impl UserRow {
    /// The language texts for this person come in: their pick, else their
    /// browser's, else German.
    pub fn language(&self) -> Language {
        effective_language(self.language.as_deref(), self.browser_language.as_deref())
    }
}

/// A person's pick, else their browser's language, else German (issue #78).
pub fn effective_language(picked: Option<&str>, browser: Option<&str>) -> Language {
    picked
        .and_then(Language::from_code)
        .or_else(|| browser.and_then(Language::from_code))
        .unwrap_or_default()
}

/// What every signed-in user may see of others, to pick a deputy.
#[derive(Debug, FromRow)]
pub struct PersonRow {
    pub id: String,
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, FromRow)]
pub struct DeputyRow {
    pub id: Uuid,
    pub deputy_id: String,
    pub deputy_name: Option<String>,
    pub deputy_email: Option<String>,
    pub starts_at: OffsetDateTime,
    pub ends_at: OffsetDateTime,
}

#[derive(Debug, FromRow)]
pub struct RoleRow {
    pub key: String,
    pub name: String,
    pub member_count: i64,
    /// In the trash since then (issue #69).
    pub deleted_at: Option<OffsetDateTime>,
}

/// Memberships count only for roles that are not in the trash.
const ACTIVE_ROLE: &str =
    "NOT EXISTS (SELECT 1 FROM roles r WHERE r.key = m.role_key AND r.deleted_at IS NOT NULL)";

/// Days a deleted role stays in the trash.
pub const TRASH_DAYS: i32 = 7;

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

/// Notes whether a person is an admin at the login provider, after a browser sign-in.
pub async fn note_admin(pool: &PgPool, id: &str, is_admin: bool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET is_admin = $2 WHERE id = $1 AND is_admin <> $2")
        .bind(id)
        .bind(is_admin)
        .execute(pool)
        .await?;
    Ok(())
}

/// Whether a person was an admin at their last browser sign-in.
pub async fn was_admin(pool: &PgPool, id: &str) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query_scalar::<_, bool>("SELECT is_admin FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .unwrap_or(false),
    )
}

/// Keys of the roles of a user, sorted.
pub async fn role_keys_of(pool: &PgPool, user_id: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT role_key FROM memberships m WHERE user_id = $1 AND {ACTIVE_ROLE} ORDER BY role_key"
    )))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn list_roles(pool: &PgPool) -> Result<Vec<RoleRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.key, r.name, count(m.user_id) AS member_count, r.deleted_at
         FROM roles r LEFT JOIN memberships m ON m.role_key = r.key
         GROUP BY r.key, r.name
         ORDER BY lower(r.name), r.key",
    )
    .fetch_all(pool)
    .await
}

pub async fn find_role(pool: &PgPool, key: &str) -> Result<Option<RoleRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.key, r.name, count(m.user_id) AS member_count, r.deleted_at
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
         RETURNING key, name, 0::bigint AS member_count, deleted_at",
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

/// Keys from `keys` that are not existing roles; those in the trash count as unknown.
pub async fn unknown_roles(pool: &PgPool, keys: &[String]) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT k FROM unnest($1::text[]) AS k
         WHERE NOT EXISTS (SELECT 1 FROM roles WHERE key = k AND deleted_at IS NULL)
         ORDER BY k",
    )
    .bind(keys)
    .fetch_all(pool)
    .await
}

const USER_COLUMNS: &str = "u.id, u.email, u.name, u.first_seen_at, u.last_seen_at,
    coalesce(array_agg(m.role_key ORDER BY m.role_key)
                 FILTER (WHERE m.role_key IS NOT NULL
                     AND NOT EXISTS (SELECT 1 FROM roles r
                                     WHERE r.key = m.role_key AND r.deleted_at IS NOT NULL)),
             '{}') AS roles,
    u.supervisor_id, u.language, u.browser_language";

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
    // Memberships of roles in the trash stay, so restoring brings them back.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM memberships m WHERE user_id = $1 AND NOT (role_key = ANY($2)) AND {ACTIVE_ROLE}"
    )))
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

/// Sets the language a user picked, `None` to follow the browser; `false` if
/// the user does not exist.
pub async fn set_language(
    pool: &PgPool,
    id: &str,
    language: Option<Language>,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query("UPDATE users SET language = $2 WHERE id = $1")
        .bind(id)
        .bind(language.map(Language::code))
        .execute(pool)
        .await?;
    Ok(updated.rows_affected() == 1)
}

/// Notes the language a user's browser prefers, when it changed.
pub async fn note_browser_language(
    pool: &PgPool,
    id: &str,
    language: Language,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE users SET browser_language = $2
         WHERE id = $1 AND browser_language IS DISTINCT FROM $2",
    )
    .bind(id)
    .bind(language.code())
    .execute(pool)
    .await?;
    Ok(())
}

/// The language texts come in for each of `ids` the directory knows.
pub async fn languages(
    pool: &PgPool,
    ids: &[String],
) -> Result<Vec<(String, Language)>, sqlx::Error> {
    let rows: Vec<(String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT id, language, browser_language FROM users WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, picked, browser)| {
            (
                id,
                effective_language(picked.as_deref(), browser.as_deref()),
            )
        })
        .collect())
}

pub async fn user_exists(pool: &PgPool, id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)")
        .bind(id)
        .fetch_one(pool)
        .await
}

/// Sets or clears the supervisor; returns `false` if the user does not exist.
pub async fn set_supervisor(
    pool: &PgPool,
    user_id: &str,
    supervisor_id: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE users SET supervisor_id = $2 WHERE id = $1")
        .bind(user_id)
        .bind(supervisor_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn find_person(pool: &PgPool, id: &str) -> Result<Option<PersonRow>, sqlx::Error> {
    sqlx::query_as("SELECT id, name, email FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// Everyone who has signed in, or only the members of `role` (issue #80).
pub async fn list_people(pool: &PgPool, role: Option<&str>) -> Result<Vec<PersonRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT u.id, u.name, u.email FROM users u
         WHERE $1::text IS NULL OR EXISTS (
             SELECT 1 FROM memberships m WHERE m.user_id = u.id AND m.role_key = $1 AND {ACTIVE_ROLE})
         ORDER BY lower(coalesce(u.name, u.email, u.id)), u.id"
    )))
    .bind(role)
    .fetch_all(pool)
    .await
}

const DEPUTY_COLUMNS: &str = "d.id, d.deputy_id, u.name AS deputy_name, u.email AS deputy_email,
    d.starts_at, d.ends_at";

/// Deputies of a user whose period has not ended yet, earliest first.
pub async fn list_deputies(pool: &PgPool, user_id: &str) -> Result<Vec<DeputyRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DEPUTY_COLUMNS}
         FROM deputies d JOIN users u ON u.id = d.deputy_id
         WHERE d.user_id = $1 AND d.ends_at > now()
         ORDER BY d.starts_at, d.ends_at, d.id"
    )))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn insert_deputy(
    pool: &PgPool,
    user_id: &str,
    deputy_id: &str,
    starts_at: OffsetDateTime,
    ends_at: OffsetDateTime,
) -> Result<DeputyRow, sqlx::Error> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO deputies (id, user_id, deputy_id, starts_at, ends_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(user_id)
    .bind(deputy_id)
    .bind(starts_at)
    .bind(ends_at)
    .execute(pool)
    .await?;
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DEPUTY_COLUMNS} FROM deputies d JOIN users u ON u.id = d.deputy_id WHERE d.id = $1"
    )))
    .bind(id)
    .fetch_one(pool)
    .await
}

/// Removes a deputy of the user; returns `false` if there is none with this id.
pub async fn delete_deputy(pool: &PgPool, user_id: &str, id: Uuid) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM deputies WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Ids of the people who stand in for the user right now, sorted.
pub async fn active_deputy_ids(pool: &PgPool, user_id: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT deputy_id FROM deputies
         WHERE user_id = $1 AND starts_at <= now() AND now() < ends_at
         ORDER BY deputy_id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// Ids of the members of a role, sorted; empty for unknown roles.
pub async fn role_member_ids(pool: &PgPool, role_key: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT user_id FROM memberships m WHERE role_key = $1 AND {ACTIVE_ROLE} ORDER BY user_id"
    )))
    .bind(role_key)
    .fetch_all(pool)
    .await
}

/// Ids of the users for whom the user stands in right now, sorted.
pub async fn represented_ids(pool: &PgPool, deputy_id: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT user_id FROM deputies
         WHERE deputy_id = $1 AND starts_at <= now() AND now() < ends_at
         ORDER BY user_id",
    )
    .bind(deputy_id)
    .fetch_all(pool)
    .await
}

/// Ids of the users whose supervisor the user is, sorted.
pub async fn report_ids(pool: &PgPool, supervisor_id: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM users WHERE supervisor_id = $1 ORDER BY id")
        .bind(supervisor_id)
        .fetch_all(pool)
        .await
}

/// Puts a role into the trash; `false` if it does not exist or is there already.
pub async fn delete_role(pool: &PgPool, key: &str, user: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE roles SET deleted_at = now(), deleted_by = $2 WHERE key = $1 AND deleted_at IS NULL",
    )
    .bind(key)
    .bind(user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Takes a role out of the trash; `false` if it is not there.
pub async fn restore_role(pool: &PgPool, key: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE roles SET deleted_at = NULL, deleted_by = NULL
         WHERE key = $1 AND deleted_at IS NOT NULL",
    )
    .bind(key)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Removes roles that were in the trash for a week, with their memberships.
pub async fn purge_deleted_roles(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM roles WHERE deleted_at < now() - make_interval(days => $1) FOR UPDATE",
    )
    .bind(TRASH_DAYS)
    .fetch_all(&mut *transaction)
    .await?;
    sqlx::query("DELETE FROM memberships WHERE role_key = ANY($1)")
        .bind(&keys)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM roles WHERE key = ANY($1)")
        .bind(&keys)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(keys.len() as u64)
}
