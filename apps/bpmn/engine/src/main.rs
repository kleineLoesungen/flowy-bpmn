//! Engine API of the BPMN app.
//!
//! Starts instances from a deployed process version (fetched from the Store API),
//! keeps track of their tokens and completes user tasks. v1 supports a small BPMN
//! subset only: start and end events, user tasks, exclusive and parallel gateways.
//! Only `/health` exists so far; the instance API follows in its own change.

use std::process::ExitCode;

use axum::Router;

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("engine", env!("CARGO_PKG_VERSION"), async {
        Ok(Router::new())
    })
    .await
}
