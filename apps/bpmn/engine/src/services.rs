//! The Store and the directory, asked over HTTP inside the Compose network.
//! Tests use fixed answers instead.

use axum::http::StatusCode;
use flowy_bpmn_model::call::CalledFlow;
use flowy_bpmn_model::fields::DataField;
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
    /// A secret flow cannot be called by other flows (issue #73).
    #[serde(default)]
    pub visibility: Visibility,
    pub version: i32,
    pub xml: String,
    /// Definitions of the data fields the version uses (ADR 16).
    #[serde(default)]
    pub data_fields: Vec<DataField>,
    /// Working days of its call tasks, by task id: what the flows they start take (ADR 22).
    #[serde(default)]
    pub call_days: std::collections::HashMap<String, f64>,
    /// How long a working day was when the version was deployed (issue #151).
    #[serde(default = "eight_hours")]
    pub day_minutes: i32,
    /// Only documented: nobody starts it, not even a call task (issue #153).
    #[serde(default)]
    pub documentation_only: bool,
}

fn eight_hours() -> i32 {
    480
}

/// Who sees a flow in the Store (ADR 14, issue #73).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    #[default]
    Public,
    Locked,
    Secret,
}

#[derive(Clone)]
pub enum Store {
    Http {
        client: reqwest::Client,
        base: String,
    },
    #[cfg(test)]
    /// By id or key as the Store would find them.
    Fixed(std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Deployment>>>),
}

impl Store {
    pub fn from_env() -> Self {
        Self::Http {
            client: reqwest::Client::new(),
            base: base_url("STORE_URL", "http://store:8080"),
        }
    }

    /// The newest version of the flow named by id or key; keys are made of
    /// letters, digits and hyphens, so both fit into the path as they are.
    pub async fn deployment(&self, flow: &CalledFlow) -> Result<Deployment, ApiError> {
        match self {
            Self::Http { client, base } => {
                let response = client
                    .get(format!("{base}/internal/processes/{flow}/deployment"))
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
            Self::Fixed(deployments) => deployments
                .lock()
                .expect("not poisoned")
                .get(&flow.to_string())
                .cloned()
                .ok_or_else(process_not_found),
        }
    }
}

/// Supervisors and deputies (ADR 10).
#[derive(Deserialize)]
struct CredentialValue {
    value: String,
}

impl Store {
    /// The value of a credential for webhooks (ADR 18); `None` if it was removed.
    pub async fn credential(&self, key: &str) -> Result<Option<String>, ApiError> {
        match self {
            Self::Http { client, base } => {
                let mut url =
                    reqwest::Url::parse(base).map_err(|error| unavailable("store", &error))?;
                url.path_segments_mut()
                    .map_err(|()| unavailable("store", &"base URL cannot have a path"))?
                    .pop_if_empty()
                    .extend(["internal", "credentials", key]);
                let response = client
                    .get(url)
                    .send()
                    .await
                    .map_err(|error| unavailable("store", &error))?;
                if response.status() == StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                let found: CredentialValue = response
                    .error_for_status()
                    .map_err(|error| unavailable("store", &error))?
                    .json()
                    .await
                    .map_err(|error| unavailable("store", &error))?;
                Ok(Some(found.value))
            }
            #[cfg(test)]
            Self::Fixed(_) => Ok(Some(format!("secret-of-{key}"))),
        }
    }
}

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
    /// User → (name, e-mail).
    pub contacts: std::collections::HashMap<String, Contact>,
    /// Role → members.
    pub members: std::collections::HashMap<String, Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InternalUser {
    supervisor_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

/// Name and e-mail of a user, for templates (ADR 18).
#[derive(Debug, Clone, Default)]
pub struct Contact {
    pub name: Option<String>,
    pub email: Option<String>,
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

    /// Name and e-mail of a user; empty if unknown.
    pub async fn contact(&self, user: &str) -> Result<Contact, ApiError> {
        match self {
            Self::Http { client, base } => {
                let found: Option<InternalUser> = get_json(client, base, "", user).await?;
                Ok(found.map_or_else(Contact::default, |user| Contact {
                    name: user.name,
                    email: user.email,
                }))
            }
            #[cfg(test)]
            Self::Fixed(people) => Ok(people
                .lock()
                .expect("not poisoned")
                .contacts
                .get(user)
                .cloned()
                .unwrap_or_default()),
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

    /// Ids of the members of a role (issue #80: tasks go only to them).
    pub async fn members_of(&self, role: &str) -> Result<Vec<String>, ApiError> {
        match self {
            Self::Http { client, base } => {
                let mut url =
                    reqwest::Url::parse(base).map_err(|error| unavailable("directory", &error))?;
                url.path_segments_mut()
                    .map_err(|()| unavailable("directory", &"base URL cannot have a path"))?
                    .pop_if_empty()
                    .extend(["internal", "roles", role, "members"]);
                client
                    .get(url)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|error| unavailable("directory", &error))?
                    .json()
                    .await
                    .map_err(|error| unavailable("directory", &error))
            }
            #[cfg(test)]
            Self::Fixed(people) => Ok(people
                .lock()
                .expect("not poisoned")
                .members
                .get(role)
                .cloned()
                .unwrap_or_default()),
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
