//! Store API of the BPMN app.
//!
//! Owns processes, their drafts and the versions deployed from them. A deployed
//! version is immutable, so running instances always refer to the exact model
//! they were started from (ADR 4). Deploying checks the draft against the BPMN
//! subset the engine supports (ADR 3).

mod access;
mod api;
mod check;
mod conflicts;
mod db;
mod deploy;
mod involvement;
mod roles;
mod svg;
mod thinning;
mod trash;
mod working_hours;

use std::process::ExitCode;

use axum::Router;
use flowy_runtime::BoxError;
use sqlx::migrate::Migrator;

/// Migrations of the `store` schema.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("store", env!("CARGO_PKG_VERSION"), app()).await
}

async fn app() -> Result<Router, BoxError> {
    let pool = flowy_runtime::postgres::connect("store", &MIGRATOR).await?;
    let filled = db::backfill_usage(&pool).await?;
    if filled > 0 {
        tracing::info!(
            processes = filled,
            "recorded roles and elements of existing processes"
        );
    }
    let started = db::backfill_start_roles(&pool).await?;
    if started > 0 {
        tracing::info!(
            processes = started,
            "recorded who may start existing processes"
        );
    }
    let keyed = db::backfill_keys(&pool).await?;
    if keyed > 0 {
        tracing::info!(processes = keyed, "gave existing processes a key");
    }
    trash::spawn(pool.clone());
    thinning::spawn(pool.clone());
    Ok(api::router(api::AppState {
        pool,
        roles: roles::RoleCatalog::from_env(),
        involvement: involvement::Involvement::from_env(),
    }))
}
