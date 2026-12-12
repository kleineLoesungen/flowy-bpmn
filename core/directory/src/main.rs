//! Directory service: users, roles and role memberships (ADR 8).
//!
//! The gateway calls `GET /internal/enrich` after every successful login or API
//! key check. The directory then records the caller (so admins can assign roles
//! to everyone who has signed in once) and answers with the caller's roles and
//! admin flag, which Caddy passes on to the services as headers. Admins manage
//! roles and memberships through the public API under `/directory`.
//!
//! Nothing here knows about BPMN; any flowy app can use the roles. Before an
//! admin deletes a role, the directory asks `ROLE_USAGE_URL` who still uses it.

mod api;
mod db;
mod trash;

use std::process::ExitCode;

use axum::Router;
use flowy_runtime::BoxError;
use sqlx::migrate::Migrator;

/// Migrations of the `directory` schema.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Group at the login provider whose members are admins, unless `ADMIN_GROUP` is set.
const DEFAULT_ADMIN_GROUP: &str = "flowy-admins";

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("directory", env!("CARGO_PKG_VERSION"), app()).await
}

async fn app() -> Result<Router, BoxError> {
    let pool = flowy_runtime::postgres::connect("directory", &MIGRATOR).await?;
    let admin_group =
        std::env::var("ADMIN_GROUP").unwrap_or_else(|_| DEFAULT_ADMIN_GROUP.to_owned());
    trash::spawn(pool.clone());
    Ok(api::router(api::AppState {
        pool,
        admin_group,
        role_usage: api::RoleUsage::from_env(),
    }))
}
