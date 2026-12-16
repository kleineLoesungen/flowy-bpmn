//! Exporter of the BPMN app (ADR 25): flows as documentation in other
//! systems, one way and by visibility: public flows in full, locked ones by
//! name, secret ones never. Targets are modules (`targets`), Notion first.
//!
//! It reads the Store's and the directory's internal APIs, keeps per target
//! what it exported, and every `EXPORT_INTERVAL_SECONDS` (or at once after an
//! admin's change) writes what changed. Admins set targets up under
//! `/exporter`.

mod api;
mod db;
mod doc;
mod https;
mod sources;
mod targets;
#[cfg(test)]
mod tests;
mod words;
mod worker;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use flowy_runtime::BoxError;
use sqlx::migrate::Migrator;
use tokio::sync::Notify;

use crate::sources::Sources;
use crate::worker::Worker;

/// Migrations of the `exporter` schema.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("exporter", env!("CARGO_PKG_VERSION"), app()).await
}

async fn app() -> Result<Router, BoxError> {
    let env =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let pool = flowy_runtime::postgres::connect("exporter", &MIGRATOR).await?;
    let sources = Sources::new(
        &env("STORE_URL", "http://store:8080"),
        &env("DIRECTORY_URL", "http://directory:8080"),
    );
    let interval: u64 = env("EXPORT_INTERVAL_SECONDS", "60")
        .parse()
        .map_err(|_| "EXPORT_INTERVAL_SECONDS must be a number of seconds")?;
    let wake = Arc::new(Notify::new());
    let worker = Worker {
        pool: pool.clone(),
        sources: sources.clone(),
        public_url: env("PUBLIC_URL", "http://localhost")
            .trim_end_matches('/')
            .to_owned(),
        notion_api: env("NOTION_API_URL", "https://api.notion.com"),
        interval: Duration::from_secs(interval.max(5)),
        wake: wake.clone(),
    };
    tokio::spawn(worker.run());
    Ok(api::router(api::AppState {
        pool,
        sources,
        wake,
    }))
}
