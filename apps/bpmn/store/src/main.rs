//! Store API of the BPMN app.
//!
//! Owns processes, their drafts and the versions deployed from them. A deployed
//! version is immutable, so running instances always refer to the exact model
//! they were started from (ADR 4). Deploying checks the draft against the BPMN
//! subset the engine supports (ADR 3).

mod access;
mod api;
mod db;
mod deploy;

use std::process::ExitCode;

use axum::Router;
use flowy_runtime::BoxError;
use sqlx::migrate::Migrator;

/// Migrations of the `store` schema.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Group whose members may model and deploy processes, unless `ADMIN_GROUP` is set.
const DEFAULT_ADMIN_GROUP: &str = "flowy-admins";

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("store", env!("CARGO_PKG_VERSION"), app()).await
}

async fn app() -> Result<Router, BoxError> {
    let pool = flowy_runtime::postgres::connect("store", &MIGRATOR).await?;
    let admin_group =
        std::env::var("ADMIN_GROUP").unwrap_or_else(|_| DEFAULT_ADMIN_GROUP.to_owned());
    Ok(api::router(api::AppState {
        pool,
        access: access::Access::new(admin_group),
    }))
}
