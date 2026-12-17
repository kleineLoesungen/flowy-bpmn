//! The export rounds (ADR 25): every interval, or at once when an admin asks,
//! each enabled target gets what changed since its last export. Comparing the
//! Store's revision per flow with the one exported needs no outbox, and an
//! exporter that was down catches up by itself.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::db::{self, ExportedRow, TargetRow};
use crate::doc::{self, Context, Shown};
use crate::sources::{Average, Flow, RunTimes, Sources};
use crate::targets::notion::{self, Notion};
use crate::targets::{Target, TargetError};

#[derive(Clone)]
pub struct Worker {
    pub pool: PgPool,
    pub sources: Sources,
    pub public_url: String,
    pub notion_api: String,
    pub interval: Duration,
    /// Wakes the worker before its interval, e.g. after "Alles neu".
    pub wake: Arc<Notify>,
}

impl Worker {
    pub async fn run(self) {
        loop {
            self.round().await;
            tokio::select! {
                () = tokio::time::sleep(self.interval) => {}
                () = self.wake.notified() => {}
            }
        }
    }

    /// One round over every enabled target.
    pub async fn round(&self) {
        let targets = match db::list_targets(&self.pool).await {
            Ok(targets) => targets,
            Err(error) => {
                tracing::warn!(%error, "export targets cannot be read");
                return;
            }
        };
        let targets: Vec<TargetRow> = targets
            .into_iter()
            .filter(|target| target.enabled)
            .collect();
        if targets.is_empty() {
            return;
        }
        let known = match self.read_flows().await {
            Ok(known) => known,
            Err(error) => {
                for target in &targets {
                    self.finish(target.id, Some(&error)).await;
                }
                return;
            }
        };
        for target in &targets {
            let outcome = self.export_to(target, &known).await;
            self.finish(
                target.id,
                outcome.err().as_ref().map(|error| error.0.as_str()),
            )
            .await;
        }
    }

    async fn read_flows(&self) -> Result<Known, String> {
        let flows = self.sources.flows().await.map_err(|error| error.0)?;
        let role_names = self.sources.role_names().await.map_err(|error| error.0)?;
        // Secret flows stay unnamed, even where a call task starts them.
        let mut flow_names = BTreeMap::new();
        for flow in flows
            .iter()
            .filter(|flow| Shown::of(&flow.visibility).is_some())
        {
            flow_names.insert(flow.key.clone(), flow.name.clone());
            flow_names.insert(flow.id.to_string(), flow.name.clone());
        }
        Ok(Known {
            flows,
            role_names,
            flow_names,
        })
    }

    async fn finish(&self, target: Uuid, error: Option<&str>) {
        if let Some(error) = error {
            tracing::warn!(%target, error, "export round failed");
        }
        if let Err(error) = db::finish_round(&self.pool, target, error).await {
            tracing::warn!(%error, "the end of an export round cannot be noted");
        }
    }

    async fn export_to(&self, row: &TargetRow, known: &Known) -> Result<(), TargetError> {
        match row.kind.as_str() {
            "notion" => {
                let settings: notion::Settings = serde_json::from_value(row.settings.0.clone())
                    .map_err(|error| {
                        TargetError(format!("The settings cannot be read: {error}"))
                    })?;
                let state: notion::State =
                    serde_json::from_value(row.state.0.clone()).unwrap_or_default();
                let token = self
                    .sources
                    .credential(&settings.credential_key)
                    .await
                    .map_err(|error| TargetError(error.0))?;
                let mut target =
                    Notion::new(&self.notion_api, token, settings, state, &self.public_url);
                self.reconcile(row, &mut target, known).await
            }
            kind => Err(TargetError(format!("There is no target of kind {kind:?}."))),
        }
    }

    /// Brings one target in line with the flows: writes what changed, removes
    /// what is secret or deleted now.
    async fn reconcile<T: Target>(
        &self,
        row: &TargetRow,
        target: &mut T,
        known: &Known,
    ) -> Result<(), TargetError> {
        if let Some(state) = target.prepare(row.refresh).await? {
            db::save_state(&self.pool, row.id, &state)
                .await
                .map_err(|error| store_error(&error))?;
        }
        let exported: HashMap<Uuid, ExportedRow> = db::list_exported(&self.pool, row.id)
            .await
            .map_err(|error| store_error(&error))?
            .into_iter()
            .map(|exported| (exported.process_id, exported))
            .collect();
        let context = Context {
            public_url: &self.public_url,
            role_names: &known.role_names,
            flow_names: &known.flow_names,
            language: target.language(),
        };
        let mut present = HashSet::new();
        for flow in &known.flows {
            present.insert(flow.id);
            let before = exported.get(&flow.id);
            match Shown::of(&flow.visibility) {
                Some(shown) if is_stale(before, flow, shown) => {
                    let outcome = self.write(target, flow, shown, before, &context).await;
                    self.note(row.id, flow.id, outcome, flow, shown).await?;
                }
                Some(_) => {}
                None => self.remove(row.id, target, flow.id, before).await?,
            }
        }
        for gone in exported.keys().filter(|id| !present.contains(*id)) {
            self.remove(row.id, target, *gone, exported.get(gone))
                .await?;
        }
        Ok(())
    }

    async fn write<T: Target>(
        &self,
        target: &T,
        flow: &Flow,
        shown: Shown,
        before: Option<&ExportedRow>,
        context: &Context<'_>,
    ) -> Result<String, TargetError> {
        let full = shown == Shown::Full;
        let deployment = match (&flow.latest_version, full) {
            (Some(_), true) => Some(
                self.sources
                    .deployment(flow.id)
                    .await
                    .map_err(|error| TargetError(error.0))?,
            ),
            _ => None,
        };
        let diagram = match &flow.latest_version {
            Some(version) if full && version.has_diagram => self
                .sources
                .diagram(flow.id, version.number)
                .await
                .map_err(|error| TargetError(error.0))?,
            _ => None,
        };
        let doc = doc::build(flow, shown, deployment.as_ref(), diagram, context);
        target
            .write(&doc, before.and_then(|row| row.remote_id.as_deref()))
            .await
    }

    async fn note(
        &self,
        target: Uuid,
        process: Uuid,
        outcome: Result<String, TargetError>,
        flow: &Flow,
        shown: Shown,
    ) -> Result<(), TargetError> {
        match outcome {
            Ok(remote) => {
                db::save_exported(
                    &self.pool,
                    target,
                    process,
                    &remote,
                    &exported_revision(flow, shown),
                    shown.key(),
                )
                .await
            }
            Err(error) => {
                tracing::warn!(%target, %process, %error, "a flow cannot be exported");
                db::save_error(&self.pool, target, process, &error.0).await
            }
        }
        .map_err(|error| store_error(&error))
    }

    async fn remove<T: Target>(
        &self,
        target_id: Uuid,
        target: &T,
        process: Uuid,
        before: Option<&ExportedRow>,
    ) -> Result<(), TargetError> {
        let Some(before) = before else {
            return Ok(());
        };
        if let Some(remote) = &before.remote_id
            && let Err(error) = target.remove(remote).await
        {
            return db::save_error(&self.pool, target_id, process, &error.0)
                .await
                .map_err(|error| store_error(&error));
        }
        db::forget_exported(&self.pool, target_id, process)
            .await
            .map_err(|error| store_error(&error))
    }
}

/// Everything a round knows about the flows.
struct Known {
    flows: Vec<Flow>,
    role_names: BTreeMap<String, String>,
    flow_names: BTreeMap<String, String>,
}

/// Whether a flow must be written: never written, changed, shown differently,
/// or failed last time.
fn is_stale(before: Option<&ExportedRow>, flow: &Flow, shown: Shown) -> bool {
    before.is_none_or(|row| {
        row.remote_id.is_none()
            || row.error.is_some()
            || row.revision.as_deref() != Some(exported_revision(flow, shown).as_str())
            || row.shown.as_deref() != Some(shown.key())
    })
}

/// What the exporter keeps as written: the Store's revision with the version
/// of what pages look like, so a new look rewrites every page once, and the
/// averages a full page shows, so a page is rewritten when one of them changes
/// (issue #145). How many cases they come from is not shown, so not every
/// finished case rewrites the page.
/// 2: links over the query and "Vorgang starten" (issue #143).
/// 3: the average time (issue #145).
/// 4: durations in quarters and hours, averages below a day in hours (issues #151, #152).
/// 5: the columns "Besitzer" and "Rollen" (issue #156).
/// 6: the lane of everyone is "Jeder" among the roles (issue #159).
/// 7: the BPMN file below the diagram.
const PAGE_FORMAT: u32 = 7;

fn exported_revision(flow: &Flow, shown: Shown) -> String {
    let averages = flow
        .run_times
        .as_ref()
        .filter(|_| shown == Shown::Full)
        .map_or_else(String::new, averages);
    format!("{PAGE_FORMAT}:{}:{averages}", flow.revision)
}

/// The averages in days of a flow and its tasks, as one comparable text.
fn averages(run_times: &RunTimes) -> String {
    let flow = run_times
        .instances
        .map_or_else(String::new, |average| shown(&average));
    let tasks = run_times
        .tasks
        .iter()
        .map(|(task, average)| format!("{task}={}", shown(average)));
    std::iter::once(flow)
        .chain(tasks)
        .collect::<Vec<_>>()
        .join(",")
}

/// What a page shows of an average: days, or below one, hours (issue #152).
fn shown(average: &Average) -> String {
    format!("{}/{}", average.days, average.hours)
}

fn store_error(error: &sqlx::Error) -> TargetError {
    TargetError(format!("The exporter's database failed: {error}"))
}
