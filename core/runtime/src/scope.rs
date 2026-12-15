//! What an API key may do (ADR 24).
//!
//! A request with an API key carries the key's scopes in `X-Key-Scopes`;
//! browser sessions carry none and are not affected here. Each service names
//! the scope each of its write routes needs; reads need [`Scope::Read`]. A
//! write route without a scope is refused to keys, so a new route is never
//! open to them by accident. Scopes only narrow: the service still checks the
//! owner's rights on every object.

use axum::Router;
use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};

use crate::{ApiError, KEY_SCOPES_HEADER};

/// A right an API key can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Every `GET`; every key has it.
    Read,
    /// Instances and tasks: start, complete, withdraw, assign.
    Work,
    /// Flows, drafts, versions and catalogs.
    Model,
    /// The owner's admin rights.
    Admin,
}

impl Scope {
    /// All scopes, in the order they are shown.
    pub const ALL: [Self; 4] = [Self::Read, Self::Work, Self::Model, Self::Admin];

    /// The scope's name in `X-Key-Scopes`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Work => "work",
            Self::Model => "model",
            Self::Admin => "admin",
        }
    }

    /// The scope with this name, if there is one.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.key() == key)
    }
}

/// The scope a key needs for a write route (method and route pattern such as
/// `/tasks/{id}/complete`); `None` refuses keys.
pub type WriteScopes = fn(&Method, &str) -> Option<Scope>;

/// The scopes of a request's key; `None` for a browser session. A present but
/// empty header is a key without scopes, never a session.
#[must_use]
pub fn key_scopes(headers: &HeaderMap) -> Option<Vec<Scope>> {
    let value = headers.get(KEY_SCOPES_HEADER)?;
    Some(
        value
            .to_str()
            .unwrap_or_default()
            .split(',')
            .filter_map(|key| Scope::from_key(key.trim()))
            .collect(),
    )
}

/// Lets keys use the routes of `router` as `writes` says: reads with
/// [`Scope::Read`], writes with the scope `writes` names for them.
pub fn guard_keys<S: Clone + Send + Sync + 'static>(
    router: Router<S>,
    writes: WriteScopes,
) -> Router<S> {
    router.route_layer(middleware::from_fn(move |request: Request, next: Next| {
        let needed = needed_scope(&request, writes);
        check(request, next, needed)
    }))
}

/// Refuses keys on every route of `router`, reads included.
pub fn refuse_keys<S: Clone + Send + Sync + 'static>(router: Router<S>) -> Router<S> {
    router.route_layer(middleware::from_fn(|request: Request, next: Next| {
        check(request, next, None)
    }))
}

fn needed_scope(request: &Request, writes: WriteScopes) -> Option<Scope> {
    let method = request.method();
    if method == Method::GET || method == Method::HEAD {
        return Some(Scope::Read);
    }
    let path = request
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| request.uri().path(), MatchedPath::as_str);
    writes(method, path)
}

async fn check(request: Request, next: Next, needed: Option<Scope>) -> Response {
    let Some(scopes) = key_scopes(request.headers()) else {
        return next.run(request).await;
    };
    match needed {
        None => ApiError::new(
            StatusCode::FORBIDDEN,
            "key_not_allowed",
            "API keys cannot do this; sign in instead.",
        )
        .into_response(),
        Some(scope) if !scopes.contains(&scope) => ApiError::new(
            StatusCode::FORBIDDEN,
            "scope_missing",
            format!("The API key needs the scope \"{}\".", scope.key()),
        )
        .into_response(),
        Some(_) => next.run(request).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::{get, post};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn writes(method: &Method, path: &str) -> Option<Scope> {
        match (method.as_str(), path) {
            ("POST", "/tasks/{id}/complete") => Some(Scope::Work),
            _ => None,
        }
    }

    fn app() -> Router {
        guard_keys(
            Router::new()
                .route("/tasks", get(|| async { "tasks" }))
                .route("/tasks/{id}/complete", post(|| async { "done" }))
                .route("/settings", post(|| async { "saved" })),
            writes,
        )
    }

    async fn call(
        app: Router,
        method: &str,
        uri: &str,
        scopes: Option<&str>,
    ) -> (StatusCode, String) {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(scopes) = scopes {
            request = request.header("x-key-scopes", scopes);
        }
        let response = app
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn sessions_are_not_affected() {
        assert_eq!(
            call(app(), "POST", "/settings", None).await.0,
            StatusCode::OK
        );
        assert_eq!(
            call(app(), "POST", "/tasks/7/complete", None).await.0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn keys_need_the_scope_of_the_route() {
        assert_eq!(
            call(app(), "GET", "/tasks", Some("read")).await.0,
            StatusCode::OK
        );
        let (status, body) = call(app(), "POST", "/tasks/7/complete", Some("read")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("scope_missing"), "{body}");
        assert_eq!(
            call(app(), "POST", "/tasks/7/complete", Some("read, work"))
                .await
                .0,
            StatusCode::OK
        );
        let (status, _) = call(app(), "GET", "/tasks", Some("work")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn write_routes_without_a_scope_are_closed_to_keys() {
        let (status, body) = call(app(), "POST", "/settings", Some("read,work,model,admin")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("key_not_allowed"), "{body}");
    }

    #[tokio::test]
    async fn an_empty_scope_header_is_a_key_without_scopes() {
        assert_eq!(
            call(app(), "GET", "/tasks", Some("")).await.0,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn refuse_keys_closes_reads_too() {
        let app = refuse_keys(Router::new().route("/keys", get(|| async { "keys" })));
        assert_eq!(
            call(app.clone(), "GET", "/keys", Some("read")).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(call(app, "GET", "/keys", None).await.0, StatusCode::OK);
    }
}
