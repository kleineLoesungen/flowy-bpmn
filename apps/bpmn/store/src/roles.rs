//! The roles that exist, asked from the directory service (ADR 8).
//!
//! The caller's own roles come with every request; this is only needed to check
//! role references: the owner an admin picks and the roles of lanes.

use axum::http::StatusCode;
use flowy_runtime::ApiError;

/// Where the directory is reached inside the Compose network, unless `DIRECTORY_URL` is set.
const DEFAULT_DIRECTORY_URL: &str = "http://directory:8080";

#[derive(Clone)]
pub enum RoleCatalog {
    Directory {
        client: reqwest::Client,
        url: String,
    },
    /// A fixed list, for tests.
    #[cfg(test)]
    Fixed(Vec<String>),
}

impl RoleCatalog {
    pub fn from_env() -> Self {
        let url =
            std::env::var("DIRECTORY_URL").unwrap_or_else(|_| DEFAULT_DIRECTORY_URL.to_owned());
        Self::Directory {
            client: reqwest::Client::new(),
            url: format!("{}/internal/roles", url.trim_end_matches('/')),
        }
    }

    /// Keys of all roles, including `everyone`.
    pub async fn keys(&self) -> Result<Vec<String>, ApiError> {
        match self {
            Self::Directory { client, url } => {
                let response = client
                    .get(url)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|error| unavailable(&error))?;
                response.json().await.map_err(|error| unavailable(&error))
            }
            #[cfg(test)]
            Self::Fixed(keys) => Ok(std::iter::once(flowy_runtime::EVERYONE_ROLE.to_owned())
                .chain(keys.iter().cloned())
                .collect()),
        }
    }
}

fn unavailable(cause: &reqwest::Error) -> ApiError {
    tracing::error!(%cause, "the directory cannot be reached");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "directory_unavailable",
        "The list of roles cannot be loaded right now. Please try again later.",
    )
}

#[cfg(test)]
impl RoleCatalog {
    /// Keys used by the Store tests.
    pub fn for_tests() -> Self {
        Self::Fixed(vec!["staff".to_owned(), "team-leads".to_owned()])
    }
}
