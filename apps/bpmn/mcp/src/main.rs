//! MCP gateway of the BPMN app.
//!
//! Offers MCP tools (Streamable HTTP) that combine the Store and Engine APIs, such
//! as "start the latest version of a process" or "list my open tasks". It keeps no
//! data and forwards the caller identity it gets from the gateway.
//! Only `/health` exists so far; the MCP endpoint follows in its own change.

use std::process::ExitCode;

use axum::Router;

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("mcp", env!("CARGO_PKG_VERSION"), async {
        Ok(Router::new())
    })
    .await
}
