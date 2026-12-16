//! Engine API of the BPMN app (ADR 3, ADR 12).
//!
//! Starts instances from the latest deployed version of a process (fetched from
//! the Store and kept as an immutable copy), moves their tokens through the BPMN
//! flow and lets people complete their tasks. Tasks go to the members of a
//! lane's role or to the supervisor of the instance creator and their deputies
//! (ADR 10). Every change is written to an event log per instance; new tasks and
//! ended instances are passed on to notify (ADR 13). Automatic tasks – webhooks,
//! mails and documents – are run by a worker (ADR 18).

mod api;
mod automation;
mod data;
mod db;
mod due;
mod flow;
mod notifier;
mod run_times;
mod services;
mod trash;
mod web;
mod words;

use std::process::ExitCode;

use axum::Router;
use flowy_runtime::BoxError;
use sqlx::migrate::Migrator;

/// Migrations of the `engine` schema.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("engine", env!("CARGO_PKG_VERSION"), app()).await
}

async fn app() -> Result<Router, BoxError> {
    let pool = flowy_runtime::postgres::connect("engine", &MIGRATOR).await?;
    let directory = services::Directory::from_env();
    let store = services::Store::from_env();
    let notify = notifier::Notify::from_env();
    trash::spawn(pool.clone());
    due::spawn(pool.clone());
    if let Some(notify) = &notify {
        notifier::spawn(pool.clone(), directory.clone(), notify.clone());
    } else {
        tracing::info!("NOTIFY_URL is empty: nobody is notified and mail tasks fail");
    }
    automation::spawn(automation::Worker {
        pool: pool.clone(),
        store: store.clone(),
        directory: directory.clone(),
        notify,
        web: web::Web::new(),
        public_url: std::env::var("PUBLIC_URL")
            .unwrap_or_default()
            .trim()
            .trim_end_matches('/')
            .to_owned(),
    });
    Ok(api::router(api::AppState {
        pool,
        store,
        directory,
    }))
}
