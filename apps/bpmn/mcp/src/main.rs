//! MCP gateway of the BPMN app (ADR 24).
//!
//! Serves MCP over Streamable HTTP at `/mcp`, without sessions of its own.
//! Every tool calls the public API of the Store or the engine with the caller
//! identity the gateway set, so rights and API key scopes are checked there,
//! as for the editor. It keeps no data.

mod backend;
mod tools;

use std::process::ExitCode;
use std::sync::Arc;

use axum::Router;
use axum::http::Method;
use flowy_runtime::{BoxError, Scope};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::backend::Backend;
use crate::tools::Flowy;

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("mcp", env!("CARGO_PKG_VERSION"), async {
        Ok::<_, BoxError>(app_from_env())
    })
    .await
}

fn app_from_env() -> Router {
    let env =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let backend = Backend::new(
        &env("STORE_URL", "http://store:8080"),
        &env("ENGINE_URL", "http://engine:8080"),
    );
    // Requests come through the gateway with the public host name.
    let hosts: Vec<String> = env("ALLOWED_HOSTS", "localhost")
        .split(',')
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_owned)
        .collect();
    app(backend, hosts)
}

pub fn app(backend: Backend, allowed_hosts: Vec<String>) -> Router {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts(allowed_hosts);
    let service = StreamableHttpService::new(
        move || Ok(Flowy::new(backend.clone())),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    flowy_runtime::scope::guard_keys(Router::new().route_service("/mcp", service), write_scope)
}

/// Every MCP message is a POST; the tools' own calls are checked by the Store
/// and the engine with the key's scopes, so reading is enough here (ADR 24).
fn write_scope(method: &Method, path: &str) -> Option<Scope> {
    (method == Method::POST && path == "/mcp").then_some(Scope::Read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Json;
    use axum::body::Body;
    use axum::extract::{Path, State};
    use axum::http::{HeaderMap, Request, StatusCode};
    use axum::routing::{get, post};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use std::sync::Mutex;
    use tower::ServiceExt;

    const FLOW_ID: &str = "0b8f6a52-6d0e-4c4e-9a43-0f1d8f6c2a10";

    /// What the stand-in Store and engine were asked, with the caller's headers.
    #[derive(Clone, Default)]
    struct Seen(Arc<Mutex<Vec<(String, HeaderMap, Value)>>>);

    impl Seen {
        fn note(&self, what: &str, headers: HeaderMap, body: Value) {
            self.0
                .lock()
                .unwrap()
                .push((what.to_owned(), headers, body));
        }
    }

    /// One stand-in for Store and engine on a free port.
    async fn backend() -> (Backend, Seen) {
        let seen = Seen::default();
        let routes = Router::new()
            .route(
                "/processes",
                get(|| async { Json(json!([{ "id": FLOW_ID, "key": "urlaub", "name": "Urlaubsantrag" }])) }),
            )
            .route(
                "/instances",
                post(|State(seen): State<Seen>, headers: HeaderMap, Json(body): Json<Value>| async move {
                    seen.note("start", headers, body);
                    (StatusCode::CREATED, Json(json!({ "id": "i-1", "name": "Urlaubsantrag - Ada" })))
                }),
            )
            .route(
                "/tasks",
                get(|| async {
                    Json(json!([{ "id": "t-1", "instanceId": "i-1" }, { "id": "t-9", "instanceId": "i-0" }]))
                }),
            )
            .route(
                "/tasks/{id}/complete",
                post(|Path(id): Path<String>, State(seen): State<Seen>, headers: HeaderMap, Json(body): Json<Value>| async move {
                    seen.note(&format!("complete {id}"), headers, body);
                    (
                        StatusCode::FORBIDDEN,
                        Json(json!({ "error": "scope_missing", "message": "The API key needs the scope \"work\"." })),
                    )
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        (Backend::new(&url, &url), seen)
    }

    /// One JSON-RPC message to `/mcp` as an agent with an API key would send it
    /// (protocol 2026-07-28: no session, version and capabilities in every request).
    async fn rpc(app: &Router, scopes: &str, mut message: Value) -> (StatusCode, Value) {
        if message.get("params").is_none() {
            message["params"] = json!({});
        }
        message["params"]["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        let mut request = Request::post("/mcp");
        if let Some(name) = message["params"]["name"].as_str() {
            request = request.header("mcp-name", name);
        }
        let request = request
            .header("host", "flowy.example.com")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2026-07-28")
            .header("mcp-method", message["method"].as_str().unwrap_or_default())
            .header("x-user-id", "ada")
            .header("x-user-name", "Ada Jürgens".as_bytes())
            .header("x-user-roles", "everyone,staff")
            .header("x-key-scopes", scopes)
            .body(Body::from(message.to_string()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes);
        // An event stream carries the JSON in its data lines.
        let json = text
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .find(|data| !data.is_empty())
            .map_or_else(|| serde_json::from_str(&text), serde_json::from_str)
            .unwrap_or(Value::Null);
        (status, json)
    }

    fn call(name: &str, arguments: &Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": name, "arguments": arguments } })
    }

    #[tokio::test]
    async fn every_kind_of_tool_is_offered() {
        let (backend, _) = backend().await;
        let app = app(backend, vec!["flowy.example.com".to_owned()]);

        let (status, list) = rpc(
            &app,
            "read,work",
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        for expected in [
            "list_flows",
            "get_flow",
            "my_tasks",
            "start_instance",
            "complete_task",
            "save_draft",
            "deploy_flow",
            "create_data_field",
        ] {
            assert!(names.contains(&expected), "{expected} missing in {names:?}");
        }
    }

    #[tokio::test]
    async fn tools_act_with_the_callers_identity() {
        let (backend, seen) = backend().await;
        let app = app(backend, vec!["flowy.example.com".to_owned()]);
        let (_, started) = rpc(
            &app,
            "read,work",
            call("start_instance", &json!({ "flow": "urlaub" })),
        )
        .await;
        let result = &started["result"];
        assert_eq!(result["isError"], json!(false), "{started}");
        let content: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(content["instance"]["id"], "i-1");
        assert_eq!(
            content["myOpenTasks"],
            json!([{ "id": "t-1", "instanceId": "i-1" }])
        );

        let (_, refused) = rpc(
            &app,
            "read",
            call(
                "complete_task",
                &json!({ "task_id": "t-1", "values": { "tage": 3 } }),
            ),
        )
        .await;
        assert_eq!(refused["result"]["isError"], json!(true), "{refused}");
        assert_eq!(
            refused["result"]["content"][0]["text"],
            "403 scope_missing: The API key needs the scope \"work\"."
        );

        let seen = seen.0.lock().unwrap();
        let (what, headers, body) = &seen[0];
        assert_eq!(what, "start");
        assert_eq!(
            body,
            &json!({ "processId": FLOW_ID }),
            "the key was turned into the flow's id"
        );
        assert_eq!(headers["x-user-id"], "ada");
        assert_eq!(headers["x-user-name"].as_bytes(), "Ada Jürgens".as_bytes());
        assert_eq!(headers["x-key-scopes"], "read,work");
        let (what, headers, body) = &seen[1];
        assert_eq!(what, "complete t-1");
        assert_eq!(
            headers["x-key-scopes"], "read",
            "the backend decides with the key's scopes"
        );
        assert_eq!(body["values"], json!({ "tage": 3 }));
    }

    /// A message of a client on an older protocol: no meta, no method headers.
    async fn legacy(
        app: &Router,
        version: Option<&str>,
        message: Value,
    ) -> (StatusCode, HeaderMap, String) {
        let mut request = Request::post("/mcp")
            .header("host", "flowy.example.com")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-user-id", "ada")
            .header("x-key-scopes", "read");
        if let Some(version) = version {
            request = request.header("mcp-protocol-version", version);
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::from(message.to_string())).unwrap())
            .await
            .unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    #[tokio::test]
    async fn clients_on_the_older_protocol_work_without_sessions() {
        let (backend, _) = backend().await;
        let app = app(backend, vec!["flowy.example.com".to_owned()]);
        let initialize = json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "agent", "version": "1" } }
        });
        let (status, headers, body) = legacy(&app, None, initialize).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains("2025-06-18"), "{body}");
        assert!(
            headers.get("mcp-session-id").is_none(),
            "no sessions to keep"
        );

        let (status, _, body) = legacy(
            &app,
            Some("2025-06-18"),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
        assert!(status.is_success(), "{status} {body}");
        let (status, _, body) = legacy(
            &app,
            Some("2025-06-18"),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains("list_flows"), "{body}");
    }

    #[tokio::test]
    async fn unknown_hosts_are_refused() {
        let (backend, _) = backend().await;
        let app = app(backend, vec!["flowy.example.com".to_owned()]);
        let request = Request::post("/mcp")
            .header("host", "evil.example.org")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("x-user-id", "ada")
            .body(Body::from(
                json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string(),
            ))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert!(response.status().is_client_error(), "{}", response.status());
    }
}
