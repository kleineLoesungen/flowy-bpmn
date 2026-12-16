//! What the Store asks the engine: who takes part in which process through
//! instances, to show locked processes to those involved (ADR 14), and how
//! long flows and their tasks really take (issue #145).

use std::collections::{BTreeMap, HashSet};

use axum::http::StatusCode;
use flowy_runtime::ApiError;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::working_hours::WorkingHours;

/// An average in working days and hours and how many cases or passes it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Average {
    pub days: f64,
    /// The same in working hours (issue #152).
    #[serde(default)]
    pub hours: f64,
    pub count: u64,
}

/// A flow's averages: of its completed instances, and of each task by element id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunTimes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instances: Option<Average>,
    #[serde(default)]
    pub tasks: BTreeMap<String, Average>,
}

/// What a test engine answers.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct Answers {
    pub processes: std::collections::HashMap<String, Vec<Uuid>>,
    pub run_times: BTreeMap<Uuid, RunTimes>,
}

/// Where the engine is reached inside the Compose network, unless `ENGINE_URL` is set.
const DEFAULT_ENGINE_URL: &str = "http://engine:8080";

#[derive(Clone)]
pub enum Involvement {
    Engine {
        client: reqwest::Client,
        base: String,
    },
    /// Answers that tests can change.
    #[cfg(test)]
    Fixed(std::sync::Arc<std::sync::Mutex<Answers>>),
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
                    .map_err(|error| unavailable(&error, LOCKED))?
                    .json()
                    .await
                    .map_err(|error| unavailable(&error, LOCKED))?;
                Ok(ids.into_iter().collect())
            }
            #[cfg(test)]
            Self::Fixed(answers) => Ok(answers
                .lock()
                .expect("not poisoned")
                .processes
                .get(user)
                .into_iter()
                .flatten()
                .copied()
                .collect()),
        }
    }

    /// Averages by flow, of one flow or of all; flows with nothing done are
    /// missing. Real time counts within the working `hours` (issue #152).
    pub async fn run_times(
        &self,
        process: Option<Uuid>,
        hours: WorkingHours,
    ) -> Result<BTreeMap<Uuid, RunTimes>, ApiError> {
        match self {
            Self::Engine { client, base } => {
                let only = process.map_or_else(String::new, |id| format!("&process={id}"));
                let query = format!("?start={}&end={}{only}", hours.start(), hours.end());
                client
                    .get(format!("{base}/internal/run-times{query}"))
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|error| unavailable(&error, RUN_TIMES))?
                    .json()
                    .await
                    .map_err(|error| unavailable(&error, RUN_TIMES))
            }
            #[cfg(test)]
            Self::Fixed(answers) => {
                let _ = hours;
                let run_times = &answers.lock().expect("not poisoned").run_times;
                Ok(run_times
                    .iter()
                    .filter(|(id, _)| process.is_none_or(|wanted| wanted == **id))
                    .map(|(id, times)| (*id, times.clone()))
                    .collect())
            }
        }
    }
}

const LOCKED: &str = "Locked processes cannot be checked right now. Please try again later.";
const RUN_TIMES: &str = "How long flows take cannot be told right now. Please try again later.";

fn unavailable(cause: &reqwest::Error, message: &str) -> ApiError {
    tracing::error!(%cause, "the engine cannot be reached");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "engine_unavailable",
        message.to_owned(),
    )
}
