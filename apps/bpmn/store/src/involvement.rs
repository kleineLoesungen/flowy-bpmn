//! Who takes part in which process through instances, asked from the engine
//! (ADR 14). Only needed to show locked processes to those involved.

use std::collections::HashSet;

use axum::http::StatusCode;
use flowy_runtime::ApiError;
use uuid::Uuid;

/// Where the engine is reached inside the Compose network, unless `ENGINE_URL` is set.
const DEFAULT_ENGINE_URL: &str = "http://engine:8080";

#[derive(Clone)]
pub enum Involvement {
    Engine {
        client: reqwest::Client,
        base: String,
    },
    /// Answers per user that tests can change.
    #[cfg(test)]
    Fixed(std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<Uuid>>>>),
}

impl Involvement {
    pub fn from_env() -> Self {
        let base = std::env::var("ENGINE_URL").unwrap_or_else(|_| DEFAULT_ENGINE_URL.to_owned());
        Self::Engine {
            client: reqwest::Client::new(),
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    /// Processes in which the user started an instance or has or had a task.
    pub async fn processes_of(&self, user: &str) -> Result<HashSet<Uuid>, ApiError> {
        match self {
            Self::Engine { client, base } => {
                let ids: Vec<Uuid> = client
                    .get(format!("{base}/internal/users/{user}/processes"))
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|error| unavailable(&error))?
                    .json()
                    .await
                    .map_err(|error| unavailable(&error))?;
                Ok(ids.into_iter().collect())
            }
            #[cfg(test)]
            Self::Fixed(map) => Ok(map
                .lock()
                .expect("not poisoned")
                .get(user)
                .into_iter()
                .flatten()
                .copied()
                .collect()),
        }
    }
}

fn unavailable(cause: &reqwest::Error) -> ApiError {
    tracing::error!(%cause, "the engine cannot be reached");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "engine_unavailable",
        "Locked processes cannot be checked right now. Please try again later.",
    )
}
