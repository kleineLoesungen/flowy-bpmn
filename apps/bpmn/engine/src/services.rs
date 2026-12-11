//! The Store and the directory, asked over HTTP inside the Compose network.
//! Tests use fixed answers instead.

use axum::http::StatusCode;
use flowy_bpmn_model::fields::Field;
use flowy_runtime::ApiError;
use serde::Deserialize;
use uuid::Uuid;

/// The latest deployed version of a process, from the Store.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    pub process_id: Uuid,
    pub name: String,
    pub owner_role: Option<String>,
    pub archived: bool,
    pub version: i32,
    pub xml: String,
}

#[derive(Clone)]
pub enum Store {
    Http {
        client: reqwest::Client,
        base: String,
    },
    /// Deployments by process, and the fields of catalog elements by key.
    #[cfg(test)]
    Fixed(
        std::sync::Arc<std::sync::Mutex<std::collections::HashMap<Uuid, Deployment>>>,
        std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<Field>>>>,
    ),
}

#[derive(Deserialize)]
struct CatalogElement {
    fields: Vec<Field>,
}

impl Store {
    pub fn from_env() -> Self {
        Self::Http {
            client: reqwest::Client::new(),
            base: base_url("STORE_URL", "http://store:8080"),
        }
    }

    pub async fn deployment(&self, process_id: Uuid) -> Result<Deployment, ApiError> {
        match self {
            Self::Http { client, base } => {
                let response = client
                    .get(format!("{base}/internal/processes/{process_id}/deployment"))
                    .send()
                    .await
                    .map_err(|error| unavailable("store", &error))?;
                match response.status() {
                    StatusCode::NOT_FOUND => Err(process_not_found()),
                    StatusCode::CONFLICT => Err(not_deployed()),
                    _ => response
                        .error_for_status()
                        .map_err(|error| unavailable("store", &error))?
                        .json()
                        .await
                        .map_err(|error| unavailable("store", &error)),
                }
            }
            #[cfg(test)]
            Self::Fixed(deployments, _) => deployments
                .lock()
                .expect("not poisoned")
                .get(&process_id)
                .cloned()
                .ok_or_else(process_not_found),
        }
    }
}

impl Store {
    /// The fields a task of the catalog element asks for (ADR 15); none if the
    /// element is unknown.
    pub async fn fields_of(&self, element: &str) -> Result<Vec<Field>, ApiError> {
        match self {
            Self::Http { client, base } => {
                let mut url =
                    reqwest::Url::parse(base).map_err(|error| unavailable("store", &error))?;
                url.path_segments_mut()
                    .map_err(|()| unavailable("store", &"base URL cannot have a path"))?
                    .pop_if_empty()
                    .extend(["internal", "elements", element]);
                let response = client
                    .get(url)
                    .send()
                    .await
                    .map_err(|error| unavailable("store", &error))?;
                if response.status() == StatusCode::NOT_FOUND {
                    return Ok(Vec::new());
                }
                let element: CatalogElement = response
                    .error_for_status()
                    .map_err(|error| unavailable("store", &error))?
                    .json()
                    .await
                    .map_err(|error| unavailable("store", &error))?;
                Ok(element.fields)
            }
            #[cfg(test)]
            Self::Fixed(_, fields) => Ok(fields
                .lock()
                .expect("not poisoned")
                .get(element)
                .cloned()
                .unwrap_or_default()),
        }
    }
}

/// Supervisors and deputies (ADR 10).
#[derive(Clone)]
pub enum Directory {
    Http {
        client: reqwest::Client,
        base: String,
    },
    #[cfg(test)]
    Fixed(std::sync::Arc<std::sync::Mutex<People>>),
}

/// Fixed answers for tests.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct People {
    /// User → supervisor.
    pub supervisors: std::collections::HashMap<String, String>,
    /// (user, deputy) pairs whose period runs now.
    pub deputies: Vec<(String, String)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InternalUser {
    supervisor_id: Option<String>,
}

impl Directory {
    pub fn from_env() -> Self {
        Self::Http {
            client: reqwest::Client::new(),
            base: base_url("DIRECTORY_URL", "http://directory:8080"),
        }
    }

    /// The user's supervisor; `None` also if the user never signed in.
    pub async fn supervisor_of(&self, user: &str) -> Result<Option<String>, ApiError> {
        match self {
            Self::Http { client, base } => {
                let found: Option<InternalUser> = get_json(client, base, "", user).await?;
                Ok(found.and_then(|user| user.supervisor_id))
            }
            #[cfg(test)]
            Self::Fixed(people) => Ok(people
                .lock()
                .expect("not poisoned")
                .supervisors
                .get(user)
                .cloned()),
        }
    }

    /// Who stands in for the user right now.
    pub async fn deputies_of(&self, user: &str) -> Result<Vec<String>, ApiError> {
        match self {
            Self::Http { client, base } => Ok(get_json(client, base, "/deputies", user)
                .await?
                .unwrap_or_default()),
            #[cfg(test)]
            Self::Fixed(people) => Ok(people
                .lock()
                .expect("not poisoned")
                .deputies
                .iter()
                .filter(|(for_user, _)| for_user == user)
                .map(|(_, deputy)| deputy.clone())
                .collect()),
        }
    }

    /// Whose supervisor the user is.
    pub async fn reports_of(&self, supervisor: &str) -> Result<Vec<String>, ApiError> {
        match self {
            Self::Http { client, base } => Ok(get_json(client, base, "/reports", supervisor)
                .await?
                .unwrap_or_default()),
            #[cfg(test)]
            Self::Fixed(people) => Ok(people
                .lock()
                .expect("not poisoned")
                .supervisors
                .iter()
                .filter(|(_, boss)| *boss == supervisor)
                .map(|(user, _)| user.clone())
                .collect()),
        }
    }

    /// For whom the user stands in right now.
    pub async fn represented_by(&self, deputy: &str) -> Result<Vec<String>, ApiError> {
        match self {
            Self::Http { client, base } => Ok(get_json(client, base, "/represented", deputy)
                .await?
                .unwrap_or_default()),
            #[cfg(test)]
            Self::Fixed(people) => Ok(people
                .lock()
                .expect("not poisoned")
                .deputies
                .iter()
                .filter(|(_, stand_in)| stand_in == deputy)
                .map(|(user, _)| user.clone())
                .collect()),
        }
    }
}

/// `GET {base}/internal/users/{user}{suffix}`; `None` if the user is unknown.
async fn get_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    base: &str,
    suffix: &str,
    user: &str,
) -> Result<Option<T>, ApiError> {
    let mut url = reqwest::Url::parse(base).map_err(|error| unavailable("directory", &error))?;
    url.path_segments_mut()
        .map_err(|()| unavailable("directory", &"base URL cannot have a path"))?
        .pop_if_empty()
        .extend(["internal", "users", user]);
    let url = format!("{url}{suffix}");
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| unavailable("directory", &error))?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    response
        .error_for_status()
        .map_err(|error| unavailable("directory", &error))?
        .json()
        .await
        .map(Some)
        .map_err(|error| unavailable("directory", &error))
}

fn base_url(variable: &str, default: &str) -> String {
    std::env::var(variable)
        .unwrap_or_else(|_| default.to_owned())
        .trim_end_matches('/')
        .to_owned()
}

fn unavailable(service: &'static str, cause: &dyn std::fmt::Display) -> ApiError {
    tracing::error!(%cause, service, "a service cannot be reached");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        if service == "store" {
            "store_unavailable"
        } else {
            "directory_unavailable"
        },
        format!("The {service} cannot be reached right now. Please try again later."),
    )
}

pub fn process_not_found() -> ApiError {
    ApiError::not_found("process_not_found", "There is no process with this id.")
}

fn not_deployed() -> ApiError {
    ApiError::conflict(
        "not_deployed",
        "The process has no deployed version yet, so it cannot be started.",
    )
}
