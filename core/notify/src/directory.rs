//! Who belongs to a role and how to reach a user, asked from the directory
//! over HTTP inside the Compose network. Tests use fixed answers instead.

use std::collections::HashMap;

use flowy_runtime::{ApiError, Language};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Contact {
    pub name: Option<String>,
    pub email: Option<String>,
    /// The language texts for them come in (issue #78).
    #[serde(default)]
    pub language: Language,
}

#[derive(Clone)]
pub enum Directory {
    Http {
        client: reqwest::Client,
        base: String,
    },
    #[cfg(test)]
    Fixed(std::sync::Arc<Fixed>),
}

/// Fixed answers for tests.
#[cfg(test)]
#[derive(Default)]
pub struct Fixed {
    pub members: std::collections::HashMap<String, Vec<String>>,
    pub contacts: std::collections::HashMap<String, Contact>,
    pub languages: HashMap<String, Language>,
}

impl Directory {
    pub fn from_env() -> Self {
        let base =
            std::env::var("DIRECTORY_URL").unwrap_or_else(|_| "http://directory:8080".to_owned());
        Self::Http {
            client: reqwest::Client::new(),
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    /// Ids of a role's members.
    pub async fn members(&self, role: &str) -> Result<Vec<String>, ApiError> {
        match self {
            Self::Http { client, base } => client
                .get(format!("{base}/internal/roles/{role}/members"))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(unavailable)?
                .json()
                .await
                .map_err(unavailable),
            #[cfg(test)]
            Self::Fixed(fixed) => Ok(fixed.members.get(role).cloned().unwrap_or_default()),
        }
    }

    /// The language each of `users` reads (issue #78); users the directory
    /// does not know are left out, and get German.
    pub async fn languages(&self, users: &[String]) -> Result<HashMap<String, Language>, ApiError> {
        match self {
            Self::Http { client, base } => client
                .post(format!("{base}/internal/users/languages"))
                .json(&json!({ "users": users }))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(unavailable)?
                .json()
                .await
                .map_err(unavailable),
            #[cfg(test)]
            Self::Fixed(fixed) => Ok(users
                .iter()
                .filter_map(|user| {
                    fixed
                        .languages
                        .get(user)
                        .map(|language| (user.clone(), *language))
                })
                .collect()),
        }
    }

    /// Name, e-mail and language of a user; `None` if the directory does not know them.
    pub async fn contact(&self, user_id: &str) -> Result<Option<Contact>, ApiError> {
        match self {
            Self::Http { client, base } => {
                let response = client
                    .get(format!("{base}/internal/users/{user_id}"))
                    .send()
                    .await
                    .map_err(unavailable)?;
                if response.status() == reqwest::StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                response
                    .error_for_status()
                    .map_err(unavailable)?
                    .json()
                    .await
                    .map(Some)
                    .map_err(unavailable)
            }
            #[cfg(test)]
            Self::Fixed(fixed) => Ok(fixed.contacts.get(user_id).cloned()),
        }
    }
}

#[allow(clippy::needless_pass_by_value)] // used as map_err(unavailable)
fn unavailable(error: reqwest::Error) -> ApiError {
    tracing::warn!(%error, "directory unavailable");
    ApiError::new(
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        "directory_unavailable",
        "The directory cannot be reached right now.",
    )
}
