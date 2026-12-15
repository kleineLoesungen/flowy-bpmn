//! The caller of a request, as established by the gateway.
//!
//! Caddy removes these headers from every client request and sets them only
//! after a successful login or API key check (ADR 2); the directory service
//! then adds roles and the admin flag (ADR 8). Services are reachable only
//! inside the Compose network, so the headers can be trusted there.

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::request::Parts;

use crate::ApiError;

/// Header with the stable id of the caller.
pub const USER_ID_HEADER: &str = "x-user-id";
/// Header with the caller's e-mail address, if known.
pub const USER_EMAIL_HEADER: &str = "x-user-email";
/// Header with the caller's display name, if known.
pub const USER_NAME_HEADER: &str = "x-user-name";
/// Header with the caller's groups at the login provider, comma-separated.
pub const USER_GROUPS_HEADER: &str = "x-user-groups";
/// Header with the caller's flowy roles, comma-separated (always includes `everyone`).
pub const USER_ROLES_HEADER: &str = "x-user-roles";
/// Header that is `true` if the caller is an admin.
pub const USER_ADMIN_HEADER: &str = "x-user-admin";

/// Key of the built-in role every signed-in user has.
pub const EVERYONE_ROLE: &str = "everyone";
/// Header with the scopes of the API key, comma-separated; absent for sessions.
pub const KEY_SCOPES_HEADER: &str = "x-key-scopes";

/// The authenticated caller of a request.
///
/// As an extractor it rejects requests without `X-User-Id` with 401.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub user_id: String,
    pub email: Option<String>,
    pub name: Option<String>,
    /// Groups at the login provider.
    pub groups: Vec<String>,
    /// Keys of the caller's flowy roles.
    pub roles: Vec<String>,
    /// Whether the caller is an admin (member of the admin group at the login provider).
    pub is_admin: bool,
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
            name: header(headers, USER_NAME_HEADER).map(str::to_owned),
            groups: header(headers, USER_GROUPS_HEADER).map_or_else(Vec::new, split_list),
            roles: header(headers, USER_ROLES_HEADER).map_or_else(Vec::new, split_list),
            is_admin: header(headers, USER_ADMIN_HEADER) == Some("true"),
            // Present but empty is still a key, never a session (ADR 24).
            key_scopes: headers
                .get(KEY_SCOPES_HEADER)
                .map(|value| split_list(value.to_str().unwrap_or_default())),
        })
    }

    /// Whether the caller is a member of `group` at the login provider.
    #[must_use]
    pub fn is_in_group(&self, group: &str) -> bool {
        self.groups.iter().any(|own| own == group)
    }

    /// Whether the caller has the flowy role `role`.
    #[must_use]
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.iter().any(|own| own == role)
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

/// Returns a header as trimmed text; `None` if missing, empty or not UTF-8.
/// Names like "Jürgen" arrive as UTF-8 bytes, which `to_str` would refuse.
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    std::str::from_utf8(headers.get(name)?.as_bytes())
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
        assert!(!identity.is_admin);
    }

    #[test]
    fn reads_roles_name_and_admin_flag() {
        let identity = Identity::from_headers(&headers(&[
            ("x-user-id", "u-1"),
            ("x-user-name", "Ada"),
            ("x-user-roles", "everyone,leads"),
            ("x-user-admin", "true"),
        ]))
        .unwrap();
        assert_eq!(identity.name.as_deref(), Some("Ada"));
        assert!(identity.has_role("leads"));
        assert!(!identity.has_role("staff"));
        assert!(identity.is_admin);
    }

    #[test]
    fn reads_names_beyond_ascii() {
        let mut headers = headers(&[("x-user-id", "u-1")]);
        headers.insert(
            "x-user-name",
            HeaderValue::from_bytes("Jürgen Öztürk".as_bytes()).unwrap(),
        );
        let identity = Identity::from_headers(&headers).unwrap();
        assert_eq!(identity.name.as_deref(), Some("Jürgen Öztürk"));
    }

    #[test]
    fn admin_flag_needs_exactly_true() {
        let identity =
            Identity::from_headers(&headers(&[("x-user-id", "u-1"), ("x-user-admin", "yes")]))
                .unwrap();
        assert!(!identity.is_admin);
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
    fn an_empty_scope_header_is_still_a_key() {
        let identity =
            Identity::from_headers(&headers(&[("x-user-id", "u-1"), ("x-key-scopes", "")]))
                .unwrap();
        assert_eq!(identity.key_scopes, Some(vec![]));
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
