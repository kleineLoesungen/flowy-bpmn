//! Calls to the public APIs of the Store and the engine with the caller's identity.
//!
//! The MCP service holds no rights logic (ADR 24): it forwards the identity
//! headers the gateway set, so the Store and the engine check rights and
//! scopes exactly as for the editor.

use axum::http::{HeaderMap, Method};
use serde_json::Value;

/// Headers that carry the caller's identity (ADR 2, ADR 8, ADR 24).
const IDENTITY_HEADERS: [&str; 7] = [
    flowy_runtime::USER_ID_HEADER,
    flowy_runtime::USER_EMAIL_HEADER,
    flowy_runtime::USER_NAME_HEADER,
    flowy_runtime::USER_GROUPS_HEADER,
    flowy_runtime::USER_ROLES_HEADER,
    flowy_runtime::USER_ADMIN_HEADER,
    flowy_runtime::KEY_SCOPES_HEADER,
];

#[derive(Clone)]
pub struct Backend {
    client: reqwest::Client,
    store: String,
    engine: String,
}

/// Which service a call goes to.
#[derive(Debug, Clone, Copy)]
pub enum Service {
    Store,
    Engine,
}

/// What a call sends.
pub enum Body {
    None,
    Json(Value),
    Xml(String),
}

/// A call that did not succeed, as the agent should read it.
#[derive(Debug)]
pub struct Failure(pub String);

impl Backend {
    pub fn new(store: &str, engine: &str) -> Self {
        Self {
            client: reqwest::Client::new(),
            store: store.trim_end_matches('/').to_owned(),
            engine: engine.trim_end_matches('/').to_owned(),
        }
    }

    /// Calls `path` of `service` as the caller; JSON answers come back as
    /// JSON, others (BPMN) as a string, an empty answer as `null`.
    pub async fn call(
        &self,
        caller: &HeaderMap,
        service: Service,
        method: Method,
        path: &str,
        body: Body,
    ) -> Result<Value, Failure> {
        let base = match service {
            Service::Store => &self.store,
            Service::Engine => &self.engine,
        };
        let mut request = self.client.request(method, format!("{base}{path}"));
        for name in IDENTITY_HEADERS {
            if let Some(value) = caller.get(name) {
                request = request.header(name, value);
            }
        }
        request = match body {
            Body::None => request,
            Body::Json(json) => request.json(&json),
            Body::Xml(xml) => request.header("content-type", "application/xml").body(xml),
        };
        let response = request.send().await.map_err(|error| {
            tracing::warn!(%error, ?service, "backend unreachable");
            Failure(format!(
                "The {service:?} service cannot be reached right now; try again later."
            ))
        })?;
        let status = response.status();
        let is_json = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json"));
        let text = response
            .text()
            .await
            .map_err(|error| Failure(error.to_string()))?;
        if !status.is_success() {
            return Err(Failure(describe_error(status.as_u16(), &text)));
        }
        if text.is_empty() {
            Ok(Value::Null)
        } else if is_json {
            serde_json::from_str(&text).map_err(|error| Failure(error.to_string()))
        } else {
            Ok(Value::String(text))
        }
    }
}

/// `403 scope_missing: The API key needs …` from a flowy error answer.
fn describe_error(status: u16, body: &str) -> String {
    match serde_json::from_str::<Value>(body) {
        Ok(json) => {
            let code = json["error"].as_str().unwrap_or("error");
            let message = json["message"].as_str().unwrap_or_default();
            let details = match json.get("details") {
                Some(details) => format!(" Details: {details}"),
                None => String::new(),
            };
            format!("{status} {code}: {message}{details}")
        }
        Err(_) => format!("{status}: {}", body.chars().take(500).collect::<String>()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_name_status_code_and_details() {
        assert_eq!(
            describe_error(
                403,
                r#"{"error":"scope_missing","message":"The API key needs the scope \"work\"."}"#
            ),
            "403 scope_missing: The API key needs the scope \"work\"."
        );
        assert_eq!(
            describe_error(
                422,
                r#"{"error":"invalid_bpmn","message":"Check it.","details":[{"code":"unknown_role"}]}"#
            ),
            r#"422 invalid_bpmn: Check it. Details: [{"code":"unknown_role"}]"#
        );
        assert_eq!(describe_error(502, "Bad Gateway"), "502: Bad Gateway");
    }
}
