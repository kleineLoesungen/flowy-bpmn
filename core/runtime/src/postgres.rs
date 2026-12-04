//! PostgreSQL connection with one schema per service (ADR 4).
//!
//! Each service gets its own schema and sets it as `search_path`, so its tables
//! and its migration history (`_sqlx_migrations`) never collide with another
//! service's, even when all share one database.

use std::str::FromStr;
use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection};

use crate::BoxError;

/// Connects to `DATABASE_URL`, creates `schema` if needed and runs the migrations.
///
/// # Errors
///
/// Fails if `DATABASE_URL` is missing or invalid, the database is unreachable,
/// `schema` is not a plain lowercase name, or a migration fails.
pub async fn connect(schema: &'static str, migrator: &Migrator) -> Result<PgPool, BoxError> {
    let url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is not set")?;
    let options = PgConnectOptions::from_str(&url)?;
    Ok(connect_with(options, schema, migrator).await?)
}

/// Like [`connect`], with explicit connection options (used by tests).
///
/// # Errors
///
/// See [`connect`].
pub async fn connect_with(
    options: PgConnectOptions,
    schema: &'static str,
    migrator: &Migrator,
) -> Result<PgPool, sqlx::Error> {
    if !is_plain_name(schema) {
        return Err(sqlx::Error::Configuration(
            format!("schema name {schema:?} must use only a-z, 0-9 and _").into(),
        ));
    }

    // The schema must exist before the pool's search_path can point to it.
    let mut connection = PgConnection::connect_with(&options).await?;
    sqlx::query(AssertSqlSafe(format!(
        "CREATE SCHEMA IF NOT EXISTS {schema}"
    )))
    .execute(&mut connection)
    .await?;
    connection.close().await?;

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(options.options([("search_path", schema)]))
        .await?;
    migrator.run(&pool).await?;
    Ok(pool)
}

/// Whether `name` can be used as an SQL identifier without quoting.
fn is_plain_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::is_plain_name;

    #[test]
    fn accepts_only_plain_schema_names() {
        assert!(is_plain_name("store"));
        assert!(is_plain_name("engine_v2"));
        assert!(!is_plain_name("Store"));
        assert!(!is_plain_name("2store"));
        assert!(!is_plain_name("store; DROP TABLE x"));
        assert!(!is_plain_name(""));
    }
}
