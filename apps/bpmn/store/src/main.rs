//! Store API of the BPMN app.
//!
//! Owns process definitions and their versions. A deployed version is immutable,
//! so running instances always refer to the exact model they were started from.
//! Only `/health` exists so far; the process API follows in its own change.

use std::process::ExitCode;

use axum::Router;

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("store", env!("CARGO_PKG_VERSION"), Router::new()).await
}
