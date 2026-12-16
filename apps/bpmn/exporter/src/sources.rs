//! What the exporter reads: the Store's and the directory's internal APIs
//! inside the Compose network (ADR 25). It never writes there.

use std::collections::BTreeMap;

use flowy_bpmn_model::durations::Throughput;
use flowy_bpmn_model::fields::DataField;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use time::OffsetDateTime;
use uuid::Uuid;

/// A flow as the Store lists it for the exporter.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    /// `public`, `locked` or `secret` (ADR 14, ADR 20).
    pub visibility: String,
    pub description: String,
    pub owner_role: Option<String>,
    /// Names of its tags.
    pub tags: Vec<String>,
    pub latest_version: Option<LatestVersion>,
    /// Only documented, never started (issue #153).
    #[serde(default)]
    pub documentation_only: bool,
    /// Changes whenever anything the documentation shows changes.
    pub revision: String,
    /// How long its cases and tasks really take (issue #145); not in `revision`.
    #[serde(default)]
    pub run_times: Option<RunTimes>,
}

/// An average in working days and hours and how many cases or passes it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Average {
    pub days: f64,
    /// The same in working hours (issue #152).
    #[serde(default)]
    pub hours: f64,
    pub count: u64,
}

/// A flow's averages: of its completed cases, and of each task by element id.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct RunTimes {
    #[serde(default)]
    pub instances: Option<Average>,
    #[serde(default)]
    pub tasks: BTreeMap<String, Average>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestVersion {
    pub number: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub throughput: Option<Throughput>,
    pub has_diagram: bool,
}

/// The newest version of a flow as the engine gets it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    pub xml: String,
    #[serde(default)]
    pub data_fields: Vec<DataField>,
    /// Working days of each call task, by task id (ADR 22).
    #[serde(default)]
    pub call_days: BTreeMap<String, f64>,
}

/// Why reading failed, for the admin page.
#[derive(Debug)]
pub struct SourceError(pub String);

impl std::fmt::Display for SourceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone)]
pub struct Sources {
    client: reqwest::Client,
    store: String,
    directory: String,
}

impl Sources {
    pub fn new(store: &str, directory: &str) -> Self {
        Self {
            client: reqwest::Client::new(),
            store: store.trim_end_matches('/').to_owned(),
            directory: directory.trim_end_matches('/').to_owned(),
        }
    }

    pub async fn flows(&self) -> Result<Vec<Flow>, SourceError> {
        self.json(&format!("{}/internal/export/flows", self.store))
            .await
    }

    pub async fn deployment(&self, id: Uuid) -> Result<Deployment, SourceError> {
        self.json(&format!(
            "{}/internal/processes/{id}/deployment",
            self.store
        ))
        .await
    }

    /// The drawing of a version, if the editor sent one.
    pub async fn diagram(&self, id: Uuid, number: i32) -> Result<Option<String>, SourceError> {
        let url = format!(
            "{}/internal/processes/{id}/versions/{number}/diagram",
            self.store
        );
        let response = self.get(&url).await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = success(response, &url)?;
        response
            .text()
            .await
            .map(Some)
            .map_err(|error| SourceError(error.to_string()))
    }

    pub async fn role_names(&self) -> Result<BTreeMap<String, String>, SourceError> {
        self.json(&format!("{}/internal/role-names", self.directory))
            .await
    }

    /// A secret from the Store's credentials catalog, e.g. a Notion token.
    pub async fn credential(&self, key: &str) -> Result<String, SourceError> {
        #[derive(Deserialize)]
        struct Value {
            value: String,
        }
        let url = format!(
            "{}/internal/credentials/{}",
            self.store,
            key.replace(
                |character: char| !character.is_ascii_alphanumeric() && character != '-',
                ""
            )
        );
        let value: Value = self.json(&url).await.map_err(|_| {
            SourceError(format!(
                "The credential {key:?} cannot be read; is it in the catalog?"
            ))
        })?;
        Ok(value.value)
    }

    async fn get(&self, url: &str) -> Result<reqwest::Response, SourceError> {
        self.client
            .get(url)
            .send()
            .await
            .map_err(|error| SourceError(format!("{url} cannot be reached: {error}")))
    }

    async fn json<T: DeserializeOwned>(&self, url: &str) -> Result<T, SourceError> {
        let response = success(self.get(url).await?, url)?;
        response
            .json()
            .await
            .map_err(|error| SourceError(format!("{url} answered unexpectedly: {error}")))
    }
}

fn success(response: reqwest::Response, url: &str) -> Result<reqwest::Response, SourceError> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(SourceError(format!("{url} answered {}", response.status())))
    }
}
