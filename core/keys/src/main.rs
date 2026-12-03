//! API key service.
//!
//! Caddy calls `GET /internal/verify` (`forward_auth`) for every request that carries
//! an API key (`Authorization: Bearer fk_...`). A `2xx` answer lets the request
//! through and its `X-User-*` headers become the caller's identity; any other
//! answer is returned to the client.
//!
//! Key storage and management are not implemented yet, so every key is rejected.

use std::process::ExitCode;

use axum::{Json, Router, http::StatusCode, routing::get};
use serde::Serialize;

/// Error body returned by this service.
#[derive(Debug, Serialize)]
struct ErrorBody {
    error: &'static str,
    message: &'static str,
}

/// Verifies the API key of a request on behalf of the gateway.
///
/// Rejects every request until key storage exists: failing closed is the only
/// safe default for an authentication endpoint.
async fn verify() -> (StatusCode, Json<ErrorBody>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(ErrorBody {
            error: "invalid_api_key",
            message: "The API key is unknown, expired or revoked.",
        }),
    )
}

fn router() -> Router {
    Router::new().route("/internal/verify", get(verify))
}

#[tokio::main]
async fn main() -> ExitCode {
    flowy_runtime::run("keys", env!("CARGO_PKG_VERSION"), router()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn verify_rejects_unknown_key() {
        let response = router()
            .oneshot(
                Request::get("/internal/verify")
                    .header("Authorization", "Bearer fk_unknown")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().get("X-User-Id").is_none());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"], "invalid_api_key");
    }
}
