//! The caller of a request, as established by the gateway.
//!
//! Caddy removes these headers from every client request and sets them only
//! after a successful login or API key check (ADR 2). Services are reachable
//! only inside the Compose network, so the headers can be trusted there.

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;

use crate::ApiError;

/// Header with the stable id of the caller.
pub const USER_ID_HEADER: &str = "x-user-id";
/// Header with the caller's e-mail address, if known.
pub const USER_EMAIL_HEADER: &str = "x-user-email";
/// Header with the caller's groups, comma-separated.
pub const USER_GROUPS_HEADER: &str = "x-user-groups";
/// Header with the scopes of the API key, comma-separated; absent for sessions.
pub const KEY_SCOPES_HEADER: &str = "x-key-scopes";

/// The authenticated caller of a request.
///
/// As an extractor it rejects requests without `X-User-Id` with 401.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub user_id: String,
    pub email: Option<String>,
    pub groups: Vec<String>,
    /// Scopes of the API key, or `None` for a browser session.
    pub key_scopes: Option<Vec<String>>,
}

impl Identity {
    /// Reads the identity from gateway headers; `None` if `X-User-Id` is missing or empty.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let user_id = header(headers, USER_ID_HEADER)?;
        Some(Self {
            user_id: user_id.to_owned(),
            email: header(headers, USER_EMAIL_HEADER).map(str::to_owned),
            groups: header(headers, USER_GROUPS_HEADER).map_or_else(Vec::new, split_list),
            key_scopes: header(headers, KEY_SCOPES_HEADER).map(split_list),
        })
    }

    /// Whether the caller is a member of `group`.
    #[must_use]
    pub fn is_in_group(&self, group: &str) -> bool {
        self.groups.iter().any(|own| own == group)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Identity {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(Self::from_headers(&parts.headers).ok_or_else(ApiError::unauthenticated))
    }
}

/// Returns a header as trimmed text; `None` if missing, empty or not valid text.
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)?
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(*name, HeaderValue::from_static(value));
        }
        headers
    }

    #[test]
    fn reads_user_groups_and_email() {
        let identity = Identity::from_headers(&headers(&[
            ("x-user-id", "u-1"),
            ("x-user-email", "ada@example.com"),
            ("x-user-groups", "staff, team-leads,,"),
        ]))
        .unwrap();

        assert_eq!(identity.user_id, "u-1");
        assert_eq!(identity.email.as_deref(), Some("ada@example.com"));
        assert_eq!(identity.groups, ["staff", "team-leads"]);
        assert_eq!(identity.key_scopes, None);
        assert!(identity.is_in_group("team-leads"));
        assert!(!identity.is_in_group("team"));
    }

    #[test]
    fn missing_or_blank_user_id_means_unauthenticated() {
        assert_eq!(Identity::from_headers(&headers(&[])), None);
        assert_eq!(
            Identity::from_headers(&headers(&[("x-user-id", "  ")])),
            None
        );
    }

    #[test]
    fn reads_key_scopes() {
        let identity = Identity::from_headers(&headers(&[
            ("x-user-id", "u-1"),
            ("x-key-scopes", "read,write"),
        ]))
        .unwrap();
        assert_eq!(
            identity.key_scopes,
            Some(vec!["read".into(), "write".into()])
        );
    }
}
