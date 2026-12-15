//! API key service (ADR 2, ADR 24).
//!
//! People manage their keys under `/keys`; only a hash of each key is stored.
//! Caddy calls `GET /internal/verify` (`forward_auth`) for every request that
//! carries a key (`Authorization: Bearer fk_...`). A `2xx` answer lets the
//! request through and its `X-User-*` and `X-Key-Scopes` headers become the
//! caller's identity; any other answer is returned to the client.

mod api;
mod db;
mod secret;

use std::process::ExitCode;

use axum::Router;
use flowy_runtime::BoxError;
use sqlx::migrate::Migrator;

/// Migrations of the `keys` schema.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("keys", env!("CARGO_PKG_VERSION"), app()).await
}

async fn app() -> Result<Router, BoxError> {
    let pool = flowy_runtime::postgres::connect("keys", &MIGRATOR).await?;
    Ok(api::router(api::AppState { pool }))
}
