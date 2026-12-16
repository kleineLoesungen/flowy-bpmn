//! HTTP API of the engine (ADR 12): start instances, list and complete tasks.

use crate::words::Texts;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt::Write as _;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode, header};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use flowy_bpmn_model::call::{Call, CalledFlow};
use flowy_bpmn_model::fields::DataField;
use flowy_bpmn_model::{NodeKind, Performer, ProcessModel};
use flowy_runtime::{ApiError, EVERYONE_ROLE, Identity, Scope};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::data::{self, TaskField, ValueChange, VersionField};
use crate::db::{self, EventRow, InstanceRow, NewTask, NewValue, TaskRow, ValueRow};
use crate::flow::{self, Choices, Decision, FlowError, Joins, Step};
use crate::services::{Deployment, Directory, Store};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub store: Store,
    pub directory: Directory,
}

pub fn router(state: AppState) -> Router {
    let routes = Router::new()
        .route("/instances", get(list_instances).post(start_instance))
        .route("/instances/stats", get(instance_stats))
        .route("/instances/{id}", get(get_instance))
        .route("/instances/{id}/diagram", get(instance_diagram))
        .route(
            "/instances/{id}/documents/{document}",
            get(download_document),
        )
        .route("/instances/{id}/cancel", post(cancel_instance))
        .route(
            "/instances/{id}",
            delete(delete_instance).patch(rename_instance),
        )
        .route("/instances/{id}/restore", post(restore_instance))
        .route("/trash/instances", get(deleted_instances))
        .route("/trash/old-instances", post(trash_old_instances))
        .route("/internal/users/{id}/processes", get(involved_processes))
        .route("/internal/run-times", get(crate::run_times::run_times))
        .route("/tasks", get(my_tasks))
        .route("/tasks/upcoming", get(upcoming_tasks))
        .route("/tasks/{id}/complete", post(complete_task))
        .route("/tasks/{id}/start", post(start_call))
        .route("/tasks/{id}/assignment", put(assign_task));
    flowy_runtime::scope::guard_keys(routes, write_scope).with_state(state)
}

/// What an API key needs for each write route (ADR 24): everything on
/// instances and tasks is work.
fn write_scope(method: &Method, path: &str) -> Option<Scope> {
    match (method.as_str(), path) {
        (
            "POST",
            "/instances"
            | "/instances/{id}/cancel"
            | "/instances/{id}/restore"
            | "/trash/old-instances"
            | "/tasks/{id}/complete"
            | "/tasks/{id}/start",
        )
        | ("PATCH" | "DELETE", "/instances/{id}")
        | ("PUT", "/tasks/{id}/assignment") => Some(Scope::Work),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartRequest {
    process_id: Uuid,
    /// A name of the caller's choice; by default "<flow> - <creator> <date>" (issue #83).
    #[serde(default)]
    name: Option<String>,
    /// Paths for exclusive gateways right after the start event.
    #[serde(default)]
    choices: Choices,
}

#[derive(Debug, Default, Deserialize)]
struct StartCallRequest {
    /// A name for the new instance; by default "<flow> - <creator> <date>" (issue #83).
    #[serde(default)]
    name: Option<String>,
    /// Paths for exclusive gateways right after the start event of the called flow.
    #[serde(default)]
    choices: Choices,
}

#[derive(Debug, Default, Deserialize)]
struct CompleteRequest {
    /// Paths for the exclusive gateways the task leads to (gateway id → flow id).
    #[serde(default)]
    choices: Choices,
    /// Optional; shown in the instance's history.
    comment: Option<String>,
    /// Values for the data fields the task enters, by key (ADR 15, ADR 16).
    /// A missing key keeps the current value, `null` clears it.
    #[serde(default)]
    values: Map<String, Value>,
}

/// Longest comment on a completed task, in characters.
const MAX_COMMENT_CHARS: usize = 2000;

/// Body of `POST /instances/{id}/cancel`.
#[derive(Debug, Default, Deserialize)]
struct CancelRequest {
    /// Optional reason; shown in the instance's history.
    comment: Option<String>,
}

/// Instances per page at most.
const MAX_PAGE: i64 = 100;

/// Running instances the look-ahead of upcoming tasks considers at most.
const UPCOMING_INSTANCES: i64 = 1000;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    /// `mine` (default), `involved` or `visible`.
    scope: Option<String>,
    /// `running`, `completed` or `all` (default).
    status: Option<String>,
    process_id: Option<Uuid>,
    version: Option<i32>,
    q: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatsQuery {
    process_id: Uuid,
}

#[derive(Debug, Serialize)]
struct InstancePage {
    items: Vec<Instance>,
    total: i64,
}

#[derive(Debug, Serialize)]
struct VersionCount {
    version: i32,
    running: i64,
    completed: i64,
}

/// A task that may come to the caller later in a running instance.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpcomingTask {
    instance_id: Uuid,
    node_id: String,
    name: String,
    /// For members of this role, or ...
    role: Option<String>,
    /// ... for the caller as supervisor of the person who started, or ...
    as_supervisor: bool,
    /// ... for the caller as the person who started.
    as_creator: bool,
    /// Set when the task comes only if this path is chosen.
    condition: Option<flow::Condition>,
    process: ProcessRef,
    started_by: PersonRef,
    #[serde(with = "time::serde::rfc3339")]
    started_at: OffsetDateTime,
    /// The tasks the instance waits for now.
    waiting_for: Vec<String>,
}

#[derive(Debug, Serialize)]
struct PersonRef {
    id: String,
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct ProcessRef {
    id: Uuid,
    name: String,
    version: i32,
}

/// An open task in the caller's task list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Task {
    id: Uuid,
    instance_id: Uuid,
    name: String,
    element: Option<String>,
    /// Members of this role may complete it ...
    role: Option<String>,
    /// ... or this person and their deputies (ADR 10).
    assignee: Option<String>,
    /// The member of the role who takes care of it (issue #80).
    assigned_to: Option<String>,
    /// Set when the caller completes it as deputy of the assignee.
    on_behalf_of: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    opened_at: OffsetDateTime,
    process: ProcessRef,
    started_by: PersonRef,
    #[serde(with = "time::serde::rfc3339")]
    started_at: OffsetDateTime,
    /// Paths the caller chooses when completing the task.
    decisions: Vec<Decision>,
    /// The data fields the task enters or shows, from the version (ADR 16).
    fields: Vec<TaskField>,
    /// The instance's data pool by field key, to fill in the form (ADR 15).
    values: Map<String, Value>,
    /// Call tasks (ADR 19): the flow to start instead of a form.
    #[serde(skip_serializing_if = "Option::is_none")]
    call: Option<CallRef>,
    /// The day it is due, `YYYY-MM-DD` (ADR 22); missing without a duration.
    #[serde(skip_serializing_if = "Option::is_none")]
    due_on: Option<String>,
}

impl ProcessRef {
    fn of(row: &TaskRow) -> Self {
        Self {
            id: row.process_id,
            name: row.process_name.clone(),
            version: row.version,
        }
    }
}

impl PersonRef {
    /// Whoever started the task's instance.
    fn starter_of(row: &TaskRow) -> Self {
        Self {
            id: row.instance_created_by.clone(),
            name: row.instance_created_by_name.clone(),
        }
    }
}

/// The flow a call task starts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CallRef {
    /// `None` if the flow the call task names does not exist (issue #98).
    process_id: Option<Uuid>,
    /// `None` if the Store cannot tell right now.
    process_name: Option<String>,
}

/// A task as part of an instance.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskSummary {
    id: Uuid,
    name: String,
    role: Option<String>,
    assignee: Option<String>,
    /// The member of the role who takes care of it (issue #80).
    #[serde(skip_serializing_if = "Option::is_none")]
    assigned_to: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    opened_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    completed_at: Option<OffsetDateTime>,
    completed_by: Option<String>,
    comment: Option<String>,
    /// Automatic tasks (ADR 18): `webhook`, `mail` or `document`.
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    /// Automatic tasks that are still open: attempts so far and the last error.
    #[serde(skip_serializing_if = "Option::is_none")]
    attempts: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
    /// The last error in every language (issue #78); `lastError` is its German wording.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_errors: Option<Texts>,
    /// Call tasks (ADR 19): the instance started, which the task waits for.
    #[serde(skip_serializing_if = "Option::is_none")]
    child_id: Option<Uuid>,
    /// The day it is due, `YYYY-MM-DD` (ADR 22); missing without a duration.
    #[serde(skip_serializing_if = "Option::is_none")]
    due_on: Option<String>,
}

impl From<&TaskRow> for TaskSummary {
    fn from(row: &TaskRow) -> Self {
        Self {
            id: row.id,
            name: row.name.clone(),
            role: row.role.clone(),
            assignee: row.assignee.clone(),
            assigned_to: row.assigned_to.clone(),
            opened_at: row.opened_at,
            completed_at: row.completed_at,
            completed_by: row.completed_by.clone(),
            comment: row.comment.clone(),
            action: row.action.clone(),
            attempts: (row.action.as_deref().is_some_and(|action| action != "call")
                && row.completed_at.is_none())
            .then_some(row.attempts),
            last_error: row
                .last_error
                .clone()
                .filter(|_| row.completed_at.is_none()),
            // Attempts from before have only German.
            last_errors: row
                .last_error
                .as_ref()
                .filter(|_| row.completed_at.is_none())
                .map(|de| Texts {
                    de: de.clone(),
                    en: row.last_error_en.clone().unwrap_or_else(|| de.clone()),
                }),
            child_id: row.child_instance_id,
            due_on: row.due_on.map(|date| date.to_string()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Instance {
    id: Uuid,
    /// Chosen or "<flow> - <creator> <start date>" (issue #83).
    name: String,
    process: ProcessRef,
    started_by: PersonRef,
    #[serde(with = "time::serde::rfc3339")]
    started_at: OffsetDateTime,
    /// When it ended: completed, withdrawn or cancelled.
    #[serde(with = "time::serde::rfc3339::option")]
    completed_at: Option<OffsetDateTime>,
    /// `running`, `completed`, `withdrawn` or `cancelled`.
    status: String,
    /// Only for ended instances: whether the caller may delete it (issue #66).
    #[serde(skip_serializing_if = "Option::is_none")]
    can_delete: Option<bool>,
    /// Only in the trash: when and by whom it was deleted.
    #[serde(
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    deleted_at: Option<OffsetDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deleted_by: Option<String>,
    /// Only in the detail view: whether the caller may withdraw or cancel it now.
    #[serde(skip_serializing_if = "Option::is_none")]
    can_cancel: Option<bool>,
    /// Only in the detail view: whether the caller may rename it (issue #83).
    #[serde(skip_serializing_if = "Option::is_none")]
    can_rename: Option<bool>,
    /// Open tasks in the list, all tasks in the detail view.
    tasks: Vec<TaskSummary>,
    /// Only in the detail view.
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<Vec<Event>>,
    /// Only in the detail view: where the instance stands, by BPMN element.
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<Progress>,
    /// Only in the detail view: the data pool (ADR 15).
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Vec<InstanceValue>>,
    /// Only in the detail view: every data field of the version, also the empty ones (ADR 16).
    #[serde(skip_serializing_if = "Option::is_none")]
    data_fields: Option<Vec<VersionField>>,
    /// Only in the detail view: documents written by document tasks (ADR 18).
    #[serde(skip_serializing_if = "Option::is_none")]
    documents: Option<Vec<DocumentSummary>>,
    /// Started by a call task of this instance (ADR 19).
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<InstanceRef>,
    /// Only in the detail view of a running instance whose flow has durations:
    /// the day it will likely end, `YYYY-MM-DD` (ADR 22).
    #[serde(skip_serializing_if = "Option::is_none")]
    estimated_end: Option<String>,
}

/// Another instance, as a link.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InstanceRef {
    id: Uuid,
    /// Only in the detail view.
    #[serde(skip_serializing_if = "Option::is_none")]
    process_name: Option<String>,
}

/// A document of an instance, without its content.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DocumentSummary {
    id: Uuid,
    node_id: String,
    name: String,
    media_type: String,
    /// In bytes.
    size: usize,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    /// Copied from that instance by a call task (ADR 19).
    #[serde(skip_serializing_if = "Option::is_none")]
    from_instance_id: Option<Uuid>,
}

/// A value of the data pool, with who wrote it last.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InstanceValue {
    key: String,
    label: String,
    #[serde(rename = "type")]
    field_type: String,
    value: Value,
    /// `null` for a value handed over when a call task started the instance (ADR 19).
    task_id: Option<Uuid>,
    changed_by: String,
    #[serde(with = "time::serde::rfc3339")]
    changed_at: OffsetDateTime,
}

impl From<ValueRow> for InstanceValue {
    fn from(row: ValueRow) -> Self {
        Self {
            key: row.key,
            label: row.label,
            field_type: row.field_type,
            value: row.value.0,
            task_id: row.task_id,
            changed_by: row.changed_by,
            changed_at: row.changed_at,
        }
    }
}

/// Element ids of the version's BPMN by state, for the instance view.
#[derive(Debug, Default, Serialize)]
struct Progress {
    /// Completed tasks, and events and gateways the tokens passed.
    done: Vec<String>,
    /// Open tasks and joins where tokens wait.
    active: Vec<String>,
    /// Sequence flows the tokens followed.
    flows: Vec<String>,
}

impl Instance {
    fn new(row: &InstanceRow, tasks: Vec<TaskSummary>) -> Self {
        Self {
            id: row.id,
            name: row.name.clone(),
            process: ProcessRef {
                id: row.process_id,
                name: row.process_name.clone(),
                version: row.version,
            },
            started_by: PersonRef {
                id: row.created_by.clone(),
                name: row.created_by_name.clone(),
            },
            started_at: row.created_at,
            completed_at: row.completed_at,
            status: row
                .end_reason
                .clone()
                .unwrap_or_else(|| "running".to_owned()),
            can_cancel: None,
            can_rename: None,
            can_delete: None,
            deleted_at: row.deleted_at,
            deleted_by: row.deleted_by.clone(),
            tasks,
            events: None,
            values: None,
            data_fields: None,
            documents: None,
            progress: None,
            parent: row.parent_instance_id.map(|id| InstanceRef {
                id,
                process_name: None,
            }),
            estimated_end: None,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    #[serde(with = "time::serde::rfc3339")]
    at: OffsetDateTime,
    actor: String,
    kind: String,
    task_id: Option<Uuid>,
    node_id: Option<String>,
    details: serde_json::Value,
}

impl From<EventRow> for Event {
    fn from(row: EventRow) -> Self {
        Self {
            at: row.at,
            actor: row.actor,
            kind: row.kind,
            task_id: row.task_id,
            node_id: row.node_id,
            details: serde_json::from_str(&row.details).unwrap_or_default(),
        }
    }
}

/// Starts the latest deployed version of a process.
async fn start_instance(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<StartRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<Instance>), ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    let deployment = state
        .store
        .deployment(&CalledFlow::Id(request.process_id))
        .await?;
    let start = prepare_start(&state, &caller, &deployment, &request.choices).await?;
    let name = instance_name(request.name.as_deref(), &deployment.name, &caller, today())?;
    let id = Uuid::new_v4();
    let mut transaction = state.pool.begin().await?;
    insert_started(
        &mut transaction,
        &caller,
        &deployment,
        &start,
        id,
        None,
        &name,
    )
    .await?;
    transaction.commit().await?;

    let instance = load_instance(&state.pool, id).await?;
    Ok((StatusCode::CREATED, Json(instance)))
}

/// What a start needs, found out before the transaction.
struct Start {
    model: ProcessModel,
    supervisor: Option<String>,
    step: Step,
    joins: Joins,
}

/// Checks that `caller` may start the deployment now and works out the first step.
async fn prepare_start(
    state: &AppState,
    caller: &Identity,
    deployment: &Deployment,
    choices: &Choices,
) -> Result<Start, ApiError> {
    if deployment.archived {
        return Err(ApiError::conflict(
            "process_archived",
            "The process is archived and cannot be started.",
        ));
    }
    if deployment.documentation_only {
        return Err(ApiError::conflict(
            "documentation_only",
            "The flow is only documented and cannot be started.",
        ));
    }
    let model = model_of(&deployment.xml)?;
    // The role of the start lane decides who may start (ADR 9).
    let start_role = model.start_event().role.as_deref().unwrap_or(EVERYONE_ROLE);
    if !caller.has_role(start_role) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "may_not_start",
            format!("Only members of the role {start_role:?} may start this process."),
        ));
    }
    let supervisor = if needs_supervisor(&model) {
        let supervisor = state.directory.supervisor_of(&caller.user_id).await?;
        Some(supervisor.ok_or_else(|| {
            ApiError::unprocessable(
                "no_supervisor",
                "This process needs your supervisor, but none is set for you. Ask an admin to set it.",
            )
        })?)
    } else {
        None
    };
    let mut joins = Joins::new();
    let step = flow::advance(&model, &flow::start_flows(&model), choices, &mut joins)
        .map_err(flow_error)?;
    Ok(Start {
        model,
        supervisor,
        step,
        joins,
    })
}

/// Handed over by the call task that starts the instance (ADR 19).
struct Handover<'a> {
    parent: Uuid,
    /// Values for the data fields of the new instance, as the parent has them.
    values: &'a [ValueChange],
    documents: &'a [db::DocumentRow],
}

/// Writes a new instance with its first tasks, in the caller's transaction.
async fn insert_started(
    transaction: &mut PgConnection,
    caller: &Identity,
    deployment: &Deployment,
    start: &Start,
    id: Uuid,
    handover: Option<&Handover<'_>>,
    name: &str,
) -> Result<(), ApiError> {
    db::store_definition(transaction, deployment).await?;
    db::insert_instance(
        transaction,
        id,
        deployment,
        &caller.user_id,
        caller.name.as_deref(),
        handover.map(|handover| handover.parent),
        name,
    )
    .await?;
    let mut details = json!({
        "version": deployment.version,
        "choices": start.step.used,
        "passed": started_nodes(&start.model, &start.step),
        "flows": start.step.flows,
    });
    if let Some(handover) = handover {
        write_handover(transaction, id, &caller.user_id, handover).await?;
        details["parent"] = json!(handover.parent);
        details["values"] = json!(handover.values);
        details["documents"] = json!(
            handover
                .documents
                .iter()
                .map(|document| &document.name)
                .collect::<Vec<_>>()
        );
    }
    db::insert_event(transaction, id, &caller.user_id, "started", None, &details).await?;
    let mut context = Context {
        connection: transaction,
        model: &start.model,
        instance_id: id,
        actor: &caller.user_id,
        creator: &caller.user_id,
        supervisor: start.supervisor.as_deref(),
    };
    open_tasks(&mut context, &start.step).await?;
    finish_step(&mut context, &start.joins).await?;
    Ok(())
}

/// The open task, if the caller may work on it; `forbidden` says why not.
async fn workable_task(
    state: &AppState,
    caller: &Identity,
    id: &str,
    forbidden: &'static str,
) -> Result<TaskRow, ApiError> {
    let task = find_task(&state.pool, id).await?;
    if task.completed_at.is_some() {
        return Err(task_completed());
    }
    if !may_complete(&state.directory, caller, &task).await? {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "not_your_task",
            forbidden,
        ));
    }
    Ok(task)
}

/// Writes changed values into an instance's data pool.
pub(crate) async fn write_changes(
    connection: &mut PgConnection,
    instance_id: Uuid,
    task_id: Option<Uuid>,
    actor: &str,
    changes: &[ValueChange],
) -> Result<(), sqlx::Error> {
    for change in changes {
        let new = NewValue {
            key: &change.key,
            label: &change.label,
            field_type: &change.field_type,
            value: change.value.as_ref(),
        };
        db::write_value(connection, instance_id, task_id, actor, &new).await?;
    }
    Ok(())
}

/// Puts what the calling instance hands over into the new one (ADR 19).
async fn write_handover(
    transaction: &mut PgConnection,
    id: Uuid,
    actor: &str,
    handover: &Handover<'_>,
) -> Result<(), ApiError> {
    write_changes(transaction, id, None, actor, handover.values).await?;
    for document in handover.documents {
        db::insert_document(
            transaction,
            &db::NewDocument {
                instance_id: id,
                task_id: None,
                from_instance_id: Some(handover.parent),
                node_id: &document.node_id,
                name: &document.name,
                media_type: &document.media_type,
                content: &document.content,
            },
        )
        .await?;
    }
    Ok(())
}

/// The open call task the caller may start, and what it calls.
async fn startable_call(
    state: &AppState,
    caller: &Identity,
    id: &str,
) -> Result<(TaskRow, Call), ApiError> {
    let task = workable_task(state, caller, id, "You may not start this task.").await?;
    if task.child_instance_id.is_some() {
        return Err(call_running());
    }
    let xml = db::definition_xml(&state.pool, task.process_id, task.version)
        .await?
        .ok_or_else(|| ApiError::internal(&"definition of a running instance is missing"))?;
    let model = model_of(&xml)?;
    let Some(call) = model.node(&task.node_id).and_then(|node| node.call.clone()) else {
        return Err(ApiError::conflict(
            "not_a_call",
            "This task does not start another flow; complete it instead.",
        ));
    };
    Ok((task, call))
}

/// What the calling instance hands over: of the fields the new flow uses,
/// those with equal key and those it maps (issue #72), and the newest of the
/// chosen documents.
async fn handover_of(
    transaction: &mut PgConnection,
    task: &TaskRow,
    call: &Call,
    deployment: &Deployment,
) -> Result<(Vec<ValueChange>, Vec<db::DocumentRow>), ApiError> {
    let current = current_values(transaction, task.instance_id).await?;
    let values = flowy_bpmn_model::call::hand_over(&current, &deployment.data_fields, &call.send)
        .into_iter()
        .filter_map(|(key, value)| {
            let field = deployment
                .data_fields
                .iter()
                .find(|field| field.key == key)?;
            Some(ValueChange {
                key,
                label: field.label.clone(),
                field_type: field.field_type.as_str().to_owned(),
                value: Some(value),
                previous: None,
            })
        })
        .collect();
    let mut documents = Vec::new();
    for node in &call.documents {
        documents.extend(db::latest_document(transaction, task.instance_id, node).await?);
    }
    Ok((values, documents))
}

/// A secret flow cannot be called (issue #73); admins see the conflict in the Store.
fn callable(deployment: &Deployment) -> Result<(), ApiError> {
    if deployment.visibility == crate::services::Visibility::Secret {
        return Err(ApiError::conflict(
            "called_flow_secret",
            "The flow this task starts is secret and can no longer be called; an admin must change the call.",
        ));
    }
    Ok(())
}

/// A person of the call task's lane starts the flow it names (ADR 19). The
/// new instance gets the values of the data fields it uses and the chosen
/// documents; the task waits until it ends. Answers the new instance.
async fn start_call(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<StartCallRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<Instance>), ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    let (task, call) = startable_call(&state, &caller, &id).await?;
    // The newest version, with the caller's right to start it (ADR 14).
    let deployment = state.store.deployment(&call.process).await?;
    callable(&deployment)?;
    let start = prepare_start(&state, &caller, &deployment, &request.choices).await?;
    let child = Uuid::new_v4();

    let mut transaction = state.pool.begin().await?;
    db::lock_instance(&mut transaction, task.instance_id).await?;
    let (values, documents) = handover_of(&mut transaction, &task, &call, &deployment).await?;
    let handover = Handover {
        parent: task.instance_id,
        values: &values,
        documents: &documents,
    };
    insert_started(
        &mut transaction,
        &caller,
        &deployment,
        &start,
        child,
        Some(&handover),
        &instance_name(request.name.as_deref(), &deployment.name, &caller, today())?,
    )
    .await?;
    // Under the parent's lock; nothing is kept if another start came first.
    if !db::set_task_child(&mut transaction, task.id, child).await? {
        return Err(call_running());
    }
    db::insert_event(
        &mut transaction,
        task.instance_id,
        &caller.user_id,
        "call_started",
        Some((task.id, &task.node_id)),
        &json!({ "child": child, "process": deployment.name }),
    )
    .await?;
    transaction.commit().await?;

    let instance = load_instance(&state.pool, child).await?;
    Ok((StatusCode::CREATED, Json(instance)))
}

fn call_running() -> ApiError {
    ApiError::conflict(
        "call_running",
        "The flow of this task is running already; it goes on when that instance ends.",
    )
}

/// The creator's supervisor, if the step opens a task for them (ADR 10).
async fn next_supervisor(
    state: &AppState,
    model: &ProcessModel,
    step: &Step,
    creator: &str,
) -> Result<Option<String>, ApiError> {
    if !opens_person_task(model, step) {
        return Ok(None);
    }
    let supervisor = state.directory.supervisor_of(creator).await?;
    supervisor.map(Some).ok_or_else(|| {
        ApiError::unprocessable(
            "no_supervisor",
            "The next task goes to the supervisor of the person who started, but none is set. Ask an admin to set it.",
        )
    })
}

/// Completes an open task and moves the tokens on.
async fn complete_task(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<CompleteRequest>, JsonRejection>,
) -> Result<Json<Instance>, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    let comment = comment_of(request.comment.as_deref())?;
    let task = workable_task(&state, &caller, &id, "You may not complete this task.").await?;
    if task.action.is_some() {
        // Call tasks go on when their instance ends; automatic ones by the worker.
        return Err(ApiError::conflict(
            "not_completable",
            "This task goes on by itself; a call task is started with /tasks/{id}/start.",
        ));
    }
    let (model, definitions) = version_of(&state.pool, task.process_id, task.version).await?;

    let mut transaction = state.pool.begin().await?;
    db::lock_instance(&mut transaction, task.instance_id).await?;
    let changes = entered_changes(
        &mut transaction,
        &task,
        &model,
        &definitions,
        &request.values,
    )
    .await?;
    let (step, joins, supervisor) =
        step_after(&state, &mut transaction, &model, &task, &request.choices).await?;
    if !db::complete_task(&mut transaction, task.id, &caller.user_id, comment).await? {
        return Err(task_completed());
    }
    write_changes(
        &mut transaction,
        task.instance_id,
        Some(task.id),
        &caller.user_id,
        &changes,
    )
    .await?;
    let details = completed_details(&caller, &task, &step, comment, &changes);
    let node = Some((task.id, task.node_id.as_str()));
    db::insert_event(
        &mut transaction,
        task.instance_id,
        &caller.user_id,
        "task_completed",
        node,
        &details,
    )
    .await?;
    let mut context = Context {
        connection: &mut transaction,
        model: &model,
        instance_id: task.instance_id,
        actor: &caller.user_id,
        creator: &task.instance_created_by,
        supervisor: supervisor.as_deref(),
    };
    move_on(&mut context, &step, &joins).await?;
    transaction.commit().await?;

    Ok(Json(load_instance(&state.pool, task.instance_id).await?))
}

/// The details of a `task_completed` event written for a person.
fn completed_details(
    caller: &Identity,
    task: &TaskRow,
    step: &Step,
    comment: Option<&str>,
    changes: &[ValueChange],
) -> Value {
    json!({
        "choices": step.used,
        "onBehalfOf": on_behalf_of(caller, task),
        "comment": comment,
        "passed": step.passed,
        "flows": step.flows,
        "values": changes,
    })
}

/// Where the tokens go once the task is done, the joins then, and the
/// supervisor if the next step opens a task for them.
async fn step_after(
    state: &AppState,
    connection: &mut PgConnection,
    model: &ProcessModel,
    task: &TaskRow,
    choices: &Choices,
) -> Result<(Step, Joins, Option<String>), ApiError> {
    let mut joins = db::joins_of(connection, task.instance_id).await?;
    let step = flow::advance(
        model,
        &flow::outgoing_ids(model, &task.node_id),
        choices,
        &mut joins,
    )
    .map_err(flow_error)?;
    let supervisor = next_supervisor(state, model, &step, &task.instance_created_by).await?;
    Ok((step, joins, supervisor))
}

/// What a person enters at a task changes in the data pool, checked against its fields.
async fn entered_changes(
    connection: &mut PgConnection,
    task: &TaskRow,
    model: &ProcessModel,
    definitions: &[DataField],
    values: &Map<String, Value>,
) -> Result<Vec<ValueChange>, ApiError> {
    let current = current_values(connection, task.instance_id).await?;
    let fields = data::task_fields(model, &task.node_id, definitions, &current);
    let entered = data::entered_values(&fields, values, &current)?;
    data::changed_values(&fields, &entered, &current)
}

/// Opens the tasks a step reaches and ends the instance if nothing is left.
pub(crate) async fn move_on(
    context: &mut Context<'_>,
    step: &Step,
    joins: &Joins,
) -> Result<(), ApiError> {
    open_tasks(context, step).await?;
    finish_step(context, joins).await
}

/// The data pools of the instances, by instance.
async fn pools_of(
    pool: &PgPool,
    instances: &[Uuid],
) -> Result<HashMap<Uuid, Map<String, Value>>, ApiError> {
    let mut pools: HashMap<Uuid, Map<String, Value>> = HashMap::new();
    let mut connection = pool.acquire().await?;
    for value in db::values_of(&mut connection, instances).await? {
        pools
            .entry(value.instance_id)
            .or_default()
            .insert(value.key, value.value.0);
    }
    Ok(pools)
}

/// The model and data fields of a deployed version.
async fn version_of(
    pool: &PgPool,
    process_id: Uuid,
    version: i32,
) -> Result<(ProcessModel, Vec<DataField>), ApiError> {
    let xml = db::definition_xml(pool, process_id, version)
        .await?
        .ok_or_else(|| ApiError::internal(&"definition of a running instance is missing"))?;
    let definitions = db::definition_data_fields(pool, process_id, version).await?;
    Ok((model_of(&xml)?, definitions))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssignRequest {
    /// A member of the task's role, or `null` for nobody.
    user_id: Option<String>,
}

/// Assigns an open role task to one member of the role, or to nobody (issue
/// #80). Members of the role and admins may; all members may still complete it.
/// Whoever gets it from someone else hears about it.
async fn assign_task(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<AssignRequest>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    let task = find_task(&state.pool, &id).await?;
    if task.completed_at.is_some() {
        return Err(task_completed());
    }
    let Some(role) = task.role.as_deref().filter(|_| task.action.is_none()) else {
        return Err(ApiError::conflict(
            "not_assignable",
            "Only tasks of a role are assigned; this one belongs to a person or runs by itself.",
        ));
    };
    if !caller.is_admin && !caller.has_role(role) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "not_allowed",
            "Only members of the task's role and admins assign it.",
        ));
    }
    let user = request
        .user_id
        .as_deref()
        .map(str::trim)
        .filter(|user| !user.is_empty());
    if let Some(user) = user
        && !state
            .directory
            .members_of(role)
            .await?
            .iter()
            .any(|member| member == user)
    {
        return Err(ApiError::unprocessable(
            "not_in_role",
            "A task goes only to a member of its role.",
        ));
    }
    if user == task.assigned_to.as_deref() {
        return Ok(StatusCode::NO_CONTENT);
    }
    let mut transaction = state.pool.begin().await?;
    db::lock_instance(&mut transaction, task.instance_id).await?;
    db::assign_task(&mut transaction, task.id, user).await?;
    let details = json!({ "to": user, "previous": task.assigned_to });
    let node = Some((task.id, task.node_id.as_str()));
    db::insert_event(
        &mut transaction,
        task.instance_id,
        &caller.user_id,
        "assigned",
        node,
        &details,
    )
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The name a task is shown with: a call task without a name of its own is
/// named after its flow, not its id (issue #84).
fn task_name(stored: String, own: Option<&String>, call: Option<&CallRef>) -> String {
    match (own, call.and_then(|call| call.process_name.as_ref())) {
        (None, Some(flow)) => flow.clone(),
        _ => stored,
    }
}

/// The flow a call task starts, named if the Store knows it; names are asked once.
async fn call_ref(
    store: &Store,
    names: &mut HashMap<CalledFlow, CallRef>,
    flow: &CalledFlow,
) -> CallRef {
    if let Entry::Vacant(entry) = names.entry(flow.clone()) {
        let known = match flow {
            CalledFlow::Id(id) => Some(*id),
            CalledFlow::Key(_) => None,
        };
        let called = match store.deployment(flow).await {
            // A secret flow's name is not for everyone of the calling lane (issue #73).
            Ok(deployment) if deployment.visibility == crate::services::Visibility::Secret => {
                CallRef {
                    process_id: Some(deployment.process_id),
                    process_name: None,
                }
            }
            Ok(deployment) => CallRef {
                process_id: Some(deployment.process_id),
                process_name: Some(deployment.name),
            },
            Err(error) => {
                tracing::warn!(%error, "the name of a called flow is unknown");
                CallRef {
                    process_id: known,
                    process_name: None,
                }
            }
        };
        entry.insert(called);
    }
    names[flow].clone()
}

/// The caller's open tasks: of their roles, their own, and of the people they
/// stand in for right now; never person tasks of their own instances.
async fn my_tasks(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<Task>>, ApiError> {
    let persons = persons_of(&state.directory, &caller).await?;
    let rows = db::open_tasks_for(&state.pool, &caller.roles, &persons, &caller.user_id).await?;
    let instances: Vec<Uuid> = rows.iter().map(|row| row.instance_id).collect();
    let pools = pools_of(&state.pool, &instances).await?;

    let mut models: HashMap<(Uuid, i32), (ProcessModel, Vec<DataField>)> = HashMap::new();
    let mut names: HashMap<CalledFlow, CallRef> = HashMap::new();
    let mut tasks = Vec::with_capacity(rows.len());
    for row in rows {
        let key = (row.process_id, row.version);
        if let Entry::Vacant(entry) = models.entry(key) {
            entry.insert(version_of(&state.pool, row.process_id, row.version).await?);
        }
        let (model, definitions) = &models[&key];
        let decisions = flow::decisions(model, &flow::outgoing_ids(model, &row.node_id));
        let pool = pools.get(&row.instance_id).cloned().unwrap_or_default();
        let current: HashMap<String, Value> = pool
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let fields = data::task_fields(model, &row.node_id, definitions, &current);
        let node = model.node(&row.node_id);
        let call = match node.and_then(|node| node.call.as_ref()) {
            Some(call) => Some(call_ref(&state.store, &mut names, &call.process).await),
            None => None,
        };
        let on_behalf_of = on_behalf_of(&caller, &row);
        let (process, started_by) = (ProcessRef::of(&row), PersonRef::starter_of(&row));
        let name = task_name(
            row.name,
            node.and_then(|node| node.name.as_ref()),
            call.as_ref(),
        );
        tasks.push(Task {
            process,
            started_by,
            call,
            on_behalf_of,
            id: row.id,
            instance_id: row.instance_id,
            name,
            element: row.element,
            role: row.role,
            assignee: row.assignee,
            assigned_to: row.assigned_to,
            due_on: row.due_on.map(|date| date.to_string()),
            opened_at: row.opened_at,
            started_at: row.instance_created_at,
            decisions,
            fields,
            values: pool,
        });
    }
    Ok(Json(tasks))
}

/// A page of instances with their open tasks, filtered (issue #29).
async fn list_instances(
    State(state): State<AppState>,
    caller: Identity,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<InstancePage>, ApiError> {
    let Query(query) = query.map_err(|rejection| invalid_query(&rejection.body_text()))?;
    let scope = match query.scope.as_deref() {
        None | Some("mine") => db::Scope::Mine,
        Some("involved") => db::Scope::Involved,
        Some("visible") => db::Scope::Visible,
        Some(_) => return Err(invalid_query("scope is mine, involved or visible")),
    };
    let running = match query.status.as_deref() {
        None | Some("all") => None,
        Some("running") => Some(true),
        Some("completed") => Some(false),
        Some(_) => return Err(invalid_query("status is running, completed or all")),
    };
    let persons = persons_of(&state.directory, &caller).await?;
    let viewer = viewer(&caller, &persons);
    let text = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
    let filter = db::InstanceFilter {
        scope,
        running,
        process_id: query.process_id,
        version: query.version,
        text,
    };
    let limit = query.limit.unwrap_or(50).clamp(1, MAX_PAGE);
    let offset = query.offset.unwrap_or(0).max(0);
    let (rows, total) = db::list_instances(&state.pool, &viewer, &filter, limit, offset).await?;
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let tasks = db::tasks_of(&state.pool, &ids).await?;
    let items = rows
        .iter()
        .map(|row| {
            let open = tasks
                .iter()
                .filter(|task| task.instance_id == row.id && task.completed_at.is_none())
                .map(TaskSummary::from)
                .collect();
            Instance::new(row, open)
        })
        .collect();
    Ok(Json(InstancePage { items, total }))
}

/// Visible instances of one process, counted per version.
async fn instance_stats(
    State(state): State<AppState>,
    caller: Identity,
    query: Result<Query<StatsQuery>, QueryRejection>,
) -> Result<Json<Vec<VersionCount>>, ApiError> {
    let Query(query) = query.map_err(|rejection| invalid_query(&rejection.body_text()))?;
    let persons = persons_of(&state.directory, &caller).await?;
    let counts =
        db::instance_counts(&state.pool, &viewer(&caller, &persons), query.process_id).await?;
    Ok(Json(
        counts
            .into_iter()
            .map(|(version, running, completed)| VersionCount {
                version,
                running,
                completed,
            })
            .collect(),
    ))
}

/// Whether a task of this node would come to the caller; `Some(true)` if it
/// belongs to the instance creator (lane of "everyone" or outside lanes).
fn comes_to(
    caller: &Identity,
    instance: &InstanceRow,
    node: &flowy_bpmn_model::Node,
    as_supervisor: bool,
) -> Option<bool> {
    let for_creator = node.performer.is_none()
        && node
            .role
            .as_deref()
            .is_none_or(|role| role == EVERYONE_ROLE);
    let mine = match node.performer {
        Some(Performer::CreatorSupervisor) => as_supervisor,
        None if for_creator => instance.created_by == caller.user_id,
        None => node
            .role
            .as_deref()
            .is_some_and(|role| caller.has_role(role)),
    };
    mine.then_some(for_creator)
}

/// Tasks that may come to the caller in running instances: in lanes of the
/// caller's roles, as supervisor of the person who started, or in the
/// caller's own instances in the lane of "everyone". Tasks behind an open
/// decision are marked with it.
async fn upcoming_tasks(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<UpcomingTask>>, ApiError> {
    let reports = state.directory.reports_of(&caller.user_id).await?;
    let instances = db::running_instances(&state.pool, UPCOMING_INSTANCES).await?;
    let ids: Vec<Uuid> = instances.iter().map(|row| row.id).collect();
    let tasks = db::tasks_of(&state.pool, &ids).await?;
    let mut models: HashMap<(Uuid, i32), ProcessModel> = HashMap::new();
    let mut upcoming = Vec::new();
    for instance in &instances {
        let key = (instance.process_id, instance.version);
        if let Entry::Vacant(entry) = models.entry(key) {
            let (model, _) = version_of(&state.pool, instance.process_id, instance.version).await?;
            entry.insert(model);
        }
        let model = &models[&key];
        let open: Vec<&TaskRow> = tasks
            .iter()
            .filter(|task| task.instance_id == instance.id && task.completed_at.is_none())
            .collect();
        let open_nodes: Vec<String> = open.iter().map(|task| task.node_id.clone()).collect();
        let as_supervisor =
            reports.contains(&instance.created_by) && instance.created_by != caller.user_id;
        for ahead in flow::ahead(model, &open_nodes) {
            let Some(node) = model.node(&ahead.node_id) else {
                continue;
            };
            let Some(for_creator) = comes_to(&caller, instance, node, as_supervisor) else {
                continue;
            };
            upcoming.push(UpcomingTask {
                instance_id: instance.id,
                name: node.name.clone().unwrap_or_else(|| node.id.clone()),
                node_id: ahead.node_id,
                role: node.role.clone().filter(|_| !for_creator),
                as_supervisor: node.performer.is_some(),
                as_creator: for_creator,
                condition: ahead.condition,
                process: ProcessRef {
                    id: instance.process_id,
                    name: instance.process_name.clone(),
                    version: instance.version,
                },
                started_by: PersonRef {
                    id: instance.created_by.clone(),
                    name: instance.created_by_name.clone(),
                },
                started_at: instance.created_at,
                waiting_for: open.iter().map(|task| task.name.clone()).collect(),
            });
        }
    }
    Ok(Json(upcoming))
}

/// The caller and the people the caller stands in for right now.
/// For the Store (ADR 14): ids of the processes in which the user started an
/// instance, completed a task or has an open task of their own or of someone
/// they stand in for. Tasks of roles are left out: the Store knows the lanes.
async fn involved_processes(
    State(state): State<AppState>,
    Path(user): Path<String>,
) -> Result<Json<Vec<Uuid>>, ApiError> {
    let mut persons = vec![user.clone()];
    persons.extend(state.directory.represented_by(&user).await?);
    Ok(Json(
        db::involved_processes(&state.pool, &user, &persons).await?,
    ))
}

async fn persons_of(directory: &Directory, caller: &Identity) -> Result<Vec<String>, ApiError> {
    let mut persons = vec![caller.user_id.clone()];
    persons.extend(directory.represented_by(&caller.user_id).await?);
    Ok(persons)
}

fn viewer<'a>(caller: &'a Identity, persons: &'a [String]) -> db::Viewer<'a> {
    db::Viewer {
        user: &caller.user_id,
        is_admin: caller.is_admin,
        roles: &caller.roles,
        persons,
    }
}

pub(crate) fn invalid_query(message: &str) -> ApiError {
    ApiError::bad_request("invalid_query", message.to_owned())
}

/// One instance with all tasks, its event log and its progress.
async fn get_instance(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<Json<Instance>, ApiError> {
    let (row, tasks) = visible_instance(&state, &caller, &id).await?;
    Ok(Json(instance_detail(&state, &caller, &row, &tasks).await?))
}

/// Ends a running instance early: whoever started it withdraws it (always
/// allowed), an admin or a member of the process's owner role cancels it.
/// Open tasks disappear; the history keeps them and the optional reason.
async fn cancel_instance(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<CancelRequest>, JsonRejection>,
) -> Result<Json<Instance>, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    let comment = comment_of(request.comment.as_deref())?;
    let (row, _) = visible_instance(&state, &caller, &id).await?;
    let reason = if caller.user_id == row.created_by {
        "withdrawn"
    } else if may_cancel(&caller, &row) {
        "cancelled"
    } else {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "not_allowed",
            "Only whoever started it, admins and members of the owner role may end this instance.",
        ));
    };
    if row.completed_at.is_some() {
        return Err(instance_ended());
    }
    let mut transaction = state.pool.begin().await?;
    db::lock_instance(&mut transaction, row.id).await?;
    let Some(open) = db::end_instance(&mut transaction, row.id, reason).await? else {
        return Err(instance_ended());
    };
    db::insert_event(
        &mut transaction,
        row.id,
        &caller.user_id,
        reason,
        None,
        &json!({ "comment": comment, "openTasks": open }),
    )
    .await?;
    // A call task waiting for it can be started again; what it started ends too (ADR 19).
    db::wake_caller(&mut transaction, row.id).await?;
    end_children(&mut transaction, row.id, &caller.user_id).await?;
    transaction.commit().await?;

    let (row, tasks) = visible_instance(&state, &caller, &id).await?;
    Ok(Json(instance_detail(&state, &caller, &row, &tasks).await?))
}

/// Cancels the running instances started by call tasks of `parent`, and theirs.
async fn end_children(
    transaction: &mut PgConnection,
    parent: Uuid,
    actor: &str,
) -> Result<(), ApiError> {
    let mut pending = vec![parent];
    while let Some(parent) = pending.pop() {
        for child in db::running_children(transaction, parent).await? {
            db::lock_instance(transaction, child).await?;
            let Some(open) = db::end_instance(transaction, child, "cancelled").await? else {
                continue;
            };
            db::insert_event(
                transaction,
                child,
                actor,
                "cancelled",
                None,
                &json!({ "comment": null, "openTasks": open, "byParent": parent }),
            )
            .await?;
            pending.push(child);
        }
    }
    Ok(())
}

/// The name of a new instance: the chosen one, or "<flow> - <creator> <date>"
/// with the creator's name (else id) and the start date as DD.MM.YYYY (issue #83).
/// The date is in UTC; the editor sends the default with the person's own date.
fn instance_name(
    chosen: Option<&str>,
    flow: &str,
    caller: &Identity,
    date: time::Date,
) -> Result<String, ApiError> {
    match chosen.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => valid_instance_name(name).map(str::to_owned),
        None => Ok(format!(
            "{flow} - {} {:02}.{:02}.{}",
            caller.name.as_deref().unwrap_or(&caller.user_id),
            date.day(),
            u8::from(date.month()),
            date.year()
        )),
    }
}

/// At most [`MAX_INSTANCE_NAME`] characters, not empty.
fn valid_instance_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_INSTANCE_NAME {
        return Err(ApiError::unprocessable(
            "invalid_name",
            format!("The name must have 1 to {MAX_INSTANCE_NAME} characters."),
        ));
    }
    Ok(name)
}

/// Longest name a person may choose; the default may be a bit longer.
const MAX_INSTANCE_NAME: usize = 200;

fn today() -> time::Date {
    OffsetDateTime::now_utc().date()
}

/// Whoever started it, admins and members of the owner role rename an instance (issue #83).
fn may_rename(caller: &Identity, instance: &InstanceRow) -> bool {
    caller.user_id == instance.created_by || may_cancel(caller, instance)
}

#[derive(Debug, Deserialize)]
struct RenameRequest {
    name: String,
}

/// Renames an instance; the history keeps the name before (issue #83).
async fn rename_instance(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
    body: Result<Json<RenameRequest>, JsonRejection>,
) -> Result<Json<Instance>, ApiError> {
    let Json(request) = body.map_err(|rejection| invalid_json(&rejection))?;
    let name = valid_instance_name(&request.name)?;
    let (row, _) = visible_instance(&state, &caller, &id).await?;
    if !may_rename(&caller, &row) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "not_allowed",
            "Only whoever started it, admins and members of the owner role may rename this instance.",
        ));
    }
    if name != row.name {
        let mut transaction = state.pool.begin().await?;
        db::rename_instance(&mut transaction, row.id, name).await?;
        let details = json!({ "name": name, "previous": row.name });
        db::insert_event(
            &mut transaction,
            row.id,
            &caller.user_id,
            "renamed",
            None,
            &details,
        )
        .await?;
        transaction.commit().await?;
    }
    let (row, tasks) = visible_instance(&state, &caller, &id).await?;
    Ok(Json(instance_detail(&state, &caller, &row, &tasks).await?))
}

/// Admins and members of the owner role may cancel instances of others.
fn may_cancel(caller: &Identity, instance: &InstanceRow) -> bool {
    caller.is_admin
        || instance
            .owner_role
            .as_deref()
            .is_some_and(|role| caller.has_role(role))
}

/// Moves an ended instance to the trash (admins, owner role; issue #66).
async fn delete_instance(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let (row, _) = visible_instance(&state, &caller, &id).await?;
    if !may_cancel(&caller, &row) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "not_allowed",
            "Only admins and members of the owner role may delete this instance.",
        ));
    }
    if row.completed_at.is_none() {
        return Err(ApiError::conflict(
            "instance_running",
            "Only ended instances can be deleted; withdraw or cancel it first.",
        ));
    }
    if !db::delete_instance(&state.pool, row.id, &caller.user_id).await? {
        return Err(instance_not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Periods admins may clear at once, in months (issue #69).
const CLEANUP_MONTHS: [i32; 5] = [1, 3, 6, 12, 24];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cleanup {
    /// Ended more than this many months ago.
    months: i32,
    /// Only count, change nothing.
    #[serde(default)]
    dry_run: bool,
}

#[derive(Debug, Serialize)]
struct CleanupResult {
    count: i64,
}

/// Admins put all instances that ended before a period into the trash, or
/// first count them (issue #69). Running instances stay.
async fn trash_old_instances(
    State(state): State<AppState>,
    caller: Identity,
    body: Result<Json<Cleanup>, JsonRejection>,
) -> Result<Json<CleanupResult>, ApiError> {
    if !caller.is_admin {
        return Err(ApiError::forbidden("Only admins clear old instances."));
    }
    let Json(cleanup) = body.map_err(|rejection| invalid_json(&rejection))?;
    if !CLEANUP_MONTHS.contains(&cleanup.months) {
        return Err(ApiError::unprocessable(
            "invalid_period",
            format!("months must be one of {CLEANUP_MONTHS:?}."),
        ));
    }
    let count = db::trash_ended_before(
        &state.pool,
        cleanup.months,
        &caller.user_id,
        !cleanup.dry_run,
    )
    .await?;
    Ok(Json(CleanupResult { count }))
}

/// Takes an instance out of the trash, for those who may delete it.
async fn restore_instance(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = Uuid::parse_str(&id).map_err(|_| instance_not_found())?;
    let row = db::find_instance(&state.pool, id)
        .await?
        .filter(|row| row.deleted_at.is_some() && may_cancel(&caller, row))
        .ok_or_else(instance_not_found)?;
    db::restore_instance(&state.pool, row.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The trash: deleted instances the caller may restore.
async fn deleted_instances(
    State(state): State<AppState>,
    caller: Identity,
) -> Result<Json<Vec<Instance>>, ApiError> {
    let rows = db::deleted_instances(&state.pool, caller.is_admin, &caller.roles).await?;
    Ok(Json(
        rows.iter()
            .map(|row| Instance::new(row, Vec::new()))
            .collect(),
    ))
}

/// The instance with all tasks, its history and where it stands.
async fn instance_detail(
    state: &AppState,
    caller: &Identity,
    row: &InstanceRow,
    tasks: &[TaskRow],
) -> Result<Instance, ApiError> {
    let events: Vec<Event> = db::events_of(&state.pool, row.id)
        .await?
        .into_iter()
        .map(Event::from)
        .collect();
    let mut connection = state.pool.acquire().await?;
    let values = db::values_of(&mut connection, &[row.id]).await?;
    let waiting = db::joins_of(&mut connection, row.id).await?;
    let waiting: Vec<String> = waiting.into_keys().collect();
    let progress = progress_of(tasks, &events, &waiting);
    let mut instance = Instance::new(row, tasks.iter().map(TaskSummary::from).collect());
    instance.events = Some(events);
    instance.progress = Some(progress);
    instance.values = Some(values.into_iter().map(InstanceValue::from).collect());
    let xml = db::definition_xml(&state.pool, row.process_id, row.version)
        .await?
        .ok_or_else(|| ApiError::internal(&"definition of an instance is missing"))?;
    let definitions = db::definition_data_fields(&state.pool, row.process_id, row.version).await?;
    let model = model_of(&xml)?;
    instance.data_fields = Some(data::version_fields(&model, &definitions));
    if row.completed_at.is_none() {
        let days = db::version_days(&mut connection, row.id).await?;
        let today = crate::due::today(&mut connection).await?;
        instance.estimated_end =
            estimated_end(&model, &days, tasks, today).map(|date| date.to_string());
    }
    if let Some(parent) = &mut instance.parent {
        parent.process_name = db::find_instance(&state.pool, parent.id)
            .await?
            .map(|row| row.process_name);
    }
    instance.documents = Some(
        db::documents_of(&state.pool, row.id)
            .await?
            .into_iter()
            .map(|document| DocumentSummary {
                id: document.id,
                node_id: document.node_id,
                name: document.name,
                media_type: document.media_type,
                size: document.content.len(),
                created_at: document.created_at,
                from_instance_id: document.from_instance_id,
            })
            .collect(),
    );
    instance.can_delete = Some(row.completed_at.is_some() && may_cancel(caller, row));
    instance.can_cancel = Some(
        row.completed_at.is_none() && (caller.user_id == row.created_by || may_cancel(caller, row)),
    );
    instance.can_rename = Some(may_rename(caller, row));
    Ok(instance)
}

/// The day a running instance will likely end (ADR 22): of every open task,
/// its due day (today if it has none or is overdue) plus the longest way after
/// it in working days; the latest of these. `None` if the flow has no durations.
fn estimated_end(
    model: &ProcessModel,
    days: &db::VersionDays,
    tasks: &[TaskRow],
    today: time::Date,
) -> Option<time::Date> {
    let called = |task_id: &str| days.call_days.get(task_id).copied();
    let calls = |call: &flowy_bpmn_model::call::Call| -> Option<f64> {
        model
            .nodes
            .iter()
            .find(|node| node.call.as_ref() == Some(call))
            .and_then(|node| called(&node.id))
    };
    model.throughput(calls, days.day_minutes)?;
    tasks
        .iter()
        .filter(|task| task.completed_at.is_none())
        .map(|task| {
            let from = task.due_on.filter(|due| *due > today).unwrap_or(today);
            let after = model.days_after(&task.node_id, calls, days.day_minutes);
            crate::due::add_working_days(from, whole_days(after))
        })
        .max()
}

/// Working days rounded up, for dates (issue #151).
fn whole_days(days: f64) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    // durations are small and positive
    let whole = days.max(0.0).ceil() as u32;
    whole
}

/// The BPMN of the version the instance runs on, for drawing it.
async fn instance_diagram(
    State(state): State<AppState>,
    caller: Identity,
    Path(id): Path<String>,
) -> Result<([(header::HeaderName, &'static str); 1], String), ApiError> {
    let (row, _) = visible_instance(&state, &caller, &id).await?;
    let xml = db::definition_xml(&state.pool, row.process_id, row.version)
        .await?
        .ok_or_else(|| ApiError::internal(&"definition of an instance is missing"))?;
    Ok(([(header::CONTENT_TYPE, "application/xml")], xml))
}

/// A document of the instance as a file (ADR 18); whoever sees the instance
/// may download it.
async fn download_document(
    State(state): State<AppState>,
    caller: Identity,
    Path((id, document)): Path<(String, String)>,
) -> Result<([(header::HeaderName, String); 3], String), ApiError> {
    let (row, _) = visible_instance(&state, &caller, &id).await?;
    let not_found = || ApiError::not_found("document_not_found", "This document does not exist.");
    let document = Uuid::parse_str(&document).map_err(|_| not_found())?;
    let document = db::find_document(&state.pool, document)
        .await?
        .filter(|document| document.instance_id == row.id)
        .ok_or_else(not_found)?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                format!("{}; charset=utf-8", document.media_type),
            ),
            (
                header::CONTENT_DISPOSITION,
                content_disposition(&document.name),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
        ],
        document.content,
    ))
}

/// `attachment` with an ASCII fallback and the UTF-8 name (RFC 6266, RFC 8187).
fn content_disposition(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_graphic() && !matches!(character, '"' | '\\' | ';')
                || character == ' '
            {
                character
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// The instance with all its tasks, if the caller may see it; else 404.
async fn visible_instance(
    state: &AppState,
    caller: &Identity,
    id: &str,
) -> Result<(InstanceRow, Vec<TaskRow>), ApiError> {
    let id = Uuid::parse_str(id).map_err(|_| instance_not_found())?;
    let row = db::find_instance(&state.pool, id)
        .await?
        // Deleted instances are only in the trash (issue #66).
        .filter(|row| row.deleted_at.is_none())
        .ok_or_else(instance_not_found)?;
    let tasks = db::tasks_of(&state.pool, &[id]).await?;
    if !may_see(&state.directory, caller, &row, &tasks).await? {
        return Err(instance_not_found());
    }
    Ok((row, tasks))
}

/// Done: completed tasks and what the log says the tokens passed; active:
/// open tasks and waiting joins. An element done once and active again
/// (a loop) counts as active.
fn progress_of(tasks: &[TaskRow], events: &[Event], waiting: &[String]) -> Progress {
    let mut progress = Progress::default();
    let add = |list: &mut Vec<String>, id: &str| {
        if !list.iter().any(|known| known == id) {
            list.push(id.to_owned());
        }
    };
    for event in events {
        for (key, list) in [
            ("passed", &mut progress.done),
            ("flows", &mut progress.flows),
        ] {
            if let Some(ids) = event.details.get(key).and_then(serde_json::Value::as_array) {
                for id in ids.iter().filter_map(serde_json::Value::as_str) {
                    add(list, id);
                }
            }
        }
    }
    for task in tasks {
        if task.completed_at.is_some() {
            add(&mut progress.done, &task.node_id);
        } else {
            add(&mut progress.active, &task.node_id);
        }
    }
    for gateway in waiting {
        add(&mut progress.active, gateway);
    }
    let active = progress.active.clone();
    progress.done.retain(|id| !active.contains(id));
    progress
}

/// What one action works on inside its transaction.
pub(crate) struct Context<'a> {
    pub connection: &'a mut PgConnection,
    pub model: &'a ProcessModel,
    pub instance_id: Uuid,
    pub actor: &'a str,
    /// Who started the instance; gets the tasks of "everyone" and outside lanes.
    pub creator: &'a str,
    /// The instance creator's supervisor, if the step opens a task for them.
    pub supervisor: Option<&'a str>,
}

/// Opens the tasks the step reached: for a role, for the creator's
/// supervisor, or – in the lane of "everyone" or outside lanes – for the
/// person who started (everyone may start, the rest is theirs). Automatic
/// tasks belong to nobody; the engine's worker runs them (ADR 18).
pub(crate) async fn open_tasks(context: &mut Context<'_>, step: &Step) -> Result<(), ApiError> {
    let mut due = Due::default();
    for node_id in &step.opened {
        let node = context
            .model
            .node(node_id)
            .ok_or_else(|| ApiError::internal(&"a reached task is not in the model"))?;
        let action = if node.kind == NodeKind::Call {
            Some("call")
        } else {
            node.automation
                .as_ref()
                .map(flowy_bpmn_model::Automation::action)
        };
        let (role, assignee) = match node.performer {
            _ if action.is_some_and(|action| action != "call") => (None, None),
            Some(Performer::CreatorSupervisor) => (
                None,
                Some(
                    context
                        .supervisor
                        .ok_or_else(|| ApiError::internal(&"supervisor was not looked up"))?,
                ),
            ),
            None => match node.role.as_deref() {
                Some(role) if role != EVERYONE_ROLE => (Some(role), None),
                _ => (None, Some(context.creator)),
            },
        };
        let due_on = due.on(context, node).await?;
        let task = NewTask {
            node_id,
            name: node.name.as_deref().unwrap_or(node_id),
            element: node.element.as_deref(),
            action,
            role,
            assignee,
            due_on,
        };
        let task_id = db::insert_task(context.connection, context.instance_id, &task).await?;
        db::insert_event(
            context.connection,
            context.instance_id,
            context.actor,
            "task_opened",
            Some((task_id, node_id)),
            &json!({ "role": role, "assignee": assignee, "action": action }),
        )
        .await?;
    }
    Ok(())
}

/// Due dates of the tasks one step opens (ADR 22); today and the call tasks'
/// days are looked up once, and only if a task needs them.
#[derive(Default)]
struct Due {
    today: Option<time::Date>,
    days: Option<db::VersionDays>,
}

impl Due {
    /// The day a task is due: its duration, or for a call task what the flow
    /// it starts takes, in working days from today.
    async fn on(
        &mut self,
        context: &mut Context<'_>,
        node: &flowy_bpmn_model::Node,
    ) -> Result<Option<time::Date>, ApiError> {
        if !matches!(node.kind, NodeKind::UserTask | NodeKind::Call) {
            return Ok(None);
        }
        let version = match &self.days {
            Some(days) => days,
            None => self
                .days
                .insert(db::version_days(context.connection, context.instance_id).await?),
        };
        let days = match node.kind {
            NodeKind::UserTask => node
                .duration
                .map(|duration| duration.days(version.day_minutes)),
            _ => version.call_days.get(&node.id).copied(),
        };
        // Due on whole working days, rounded up (issue #151).
        let Some(days) = days.map(flowy_bpmn_model::durations::due_days) else {
            return Ok(None);
        };
        let today = match self.today {
            Some(today) => today,
            None => *self
                .today
                .insert(crate::due::today(context.connection).await?),
        };
        Ok(Some(crate::due::add_working_days(today, days)))
    }
}

/// Stores the waiting joins and completes the instance when nothing is left.
pub(crate) async fn finish_step(context: &mut Context<'_>, joins: &Joins) -> Result<(), ApiError> {
    db::set_joins(context.connection, context.instance_id, joins).await?;
    let open = db::open_task_count(context.connection, context.instance_id).await?;
    if open == 0 && joins.is_empty() {
        db::complete_instance(context.connection, context.instance_id).await?;
        // A call task waiting for this instance goes on (ADR 19).
        db::wake_caller(context.connection, context.instance_id).await?;
        db::insert_event(
            context.connection,
            context.instance_id,
            context.actor,
            "completed",
            None,
            &json!({}),
        )
        .await?;
    }
    Ok(())
}

/// Role tasks: members of the role. Tasks of the creator: only the creator.
/// Other person tasks: the assignee or a deputy whose period runs now, never
/// the instance creator (ADR 10).
async fn may_complete(
    directory: &Directory,
    caller: &Identity,
    task: &TaskRow,
) -> Result<bool, ApiError> {
    if let Some(role) = &task.role {
        return Ok(caller.has_role(role));
    }
    let Some(assignee) = &task.assignee else {
        return Ok(false);
    };
    if assignee == &task.instance_created_by {
        return Ok(caller.user_id == *assignee);
    }
    if caller.user_id == task.instance_created_by {
        return Ok(false);
    }
    if &caller.user_id == assignee {
        return Ok(true);
    }
    Ok(directory
        .deputies_of(assignee)
        .await?
        .contains(&caller.user_id))
}

/// The creator, admins, members of the owner role, and whoever completed or
/// may complete one of its tasks.
async fn may_see(
    directory: &Directory,
    caller: &Identity,
    instance: &InstanceRow,
    tasks: &[TaskRow],
) -> Result<bool, ApiError> {
    if caller.is_admin
        || caller.user_id == instance.created_by
        || instance
            .owner_role
            .as_deref()
            .is_some_and(|role| caller.has_role(role))
        || tasks.iter().any(|task| {
            task.completed_by.as_deref() == Some(caller.user_id.as_str())
                // A role involved once, all its members keep seeing the instance.
                || task.role.as_deref().is_some_and(|role| caller.has_role(role))
        })
    {
        return Ok(true);
    }
    for task in tasks.iter().filter(|task| task.completed_at.is_none()) {
        if may_complete(directory, caller, task).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The start event and what the first step passed.
fn started_nodes(model: &ProcessModel, step: &Step) -> Vec<String> {
    std::iter::once(model.start_event().id.clone())
        .chain(step.passed.iter().cloned())
        .collect()
}

fn on_behalf_of(caller: &Identity, task: &TaskRow) -> Option<String> {
    task.assignee
        .clone()
        .filter(|assignee| assignee != &caller.user_id)
}

fn needs_supervisor(model: &ProcessModel) -> bool {
    model.nodes.iter().any(|node| node.performer.is_some())
}

pub(crate) fn opens_person_task(model: &ProcessModel, step: &Step) -> bool {
    step.opened.iter().any(|id| {
        model.node(id).is_some_and(|node| {
            matches!(node.kind, NodeKind::UserTask | NodeKind::Call) && node.performer.is_some()
        })
    })
}

pub(crate) fn model_of(xml: &str) -> Result<ProcessModel, ApiError> {
    flowy_bpmn_model::parse(xml).map_err(|problems| {
        ApiError::internal(&format!(
            "a deployed version does not parse: {} problems",
            problems.len()
        ))
    })
}

async fn find_task(pool: &PgPool, id: &str) -> Result<TaskRow, ApiError> {
    let id = Uuid::parse_str(id).map_err(|_| task_not_found())?;
    db::find_task(pool, id).await?.ok_or_else(task_not_found)
}

async fn load_instance(pool: &PgPool, id: Uuid) -> Result<Instance, ApiError> {
    let row = db::find_instance(pool, id)
        .await?
        .ok_or_else(instance_not_found)?;
    let tasks = db::tasks_of(pool, &[id]).await?;
    let open = tasks
        .iter()
        .filter(|task| task.completed_at.is_none())
        .map(TaskSummary::from)
        .collect();
    Ok(Instance::new(&row, open))
}

fn flow_error(error: FlowError) -> ApiError {
    match error {
        FlowError::ChoiceRequired(decisions) => ApiError::unprocessable(
            "choice_required",
            "Choose a path for every decision listed in the details.",
        )
        .with_details(&decisions),
        FlowError::InvalidChoice { gateway, flow } => ApiError::unprocessable(
            "invalid_choice",
            format!("The gateway {gateway:?} has no path {flow:?}."),
        ),
        FlowError::Endless => ApiError::unprocessable(
            "endless_loop",
            "The chosen paths lead in a circle without reaching a task.",
        ),
    }
}

fn task_not_found() -> ApiError {
    ApiError::not_found("task_not_found", "There is no task with this id.")
}

fn task_completed() -> ApiError {
    ApiError::conflict("task_completed", "The task has been completed already.")
}

fn instance_ended() -> ApiError {
    ApiError::conflict("instance_ended", "The instance has ended already.")
}

pub(crate) async fn current_values(
    connection: &mut PgConnection,
    instance: Uuid,
) -> Result<HashMap<String, Value>, ApiError> {
    Ok(db::values_of(connection, &[instance])
        .await?
        .into_iter()
        .map(|row| (row.key, row.value.0))
        .collect())
}

/// A trimmed comment, `None` if empty; at most `MAX_COMMENT_CHARS` characters.
fn comment_of(comment: Option<&str>) -> Result<Option<&str>, ApiError> {
    let comment = comment.map(str::trim).filter(|comment| !comment.is_empty());
    if comment.is_some_and(|comment| comment.chars().count() > MAX_COMMENT_CHARS) {
        return Err(ApiError::unprocessable(
            "invalid_comment",
            format!("A comment may have at most {MAX_COMMENT_CHARS} characters."),
        ));
    }
    Ok(comment)
}

fn instance_not_found() -> ApiError {
    ApiError::not_found("instance_not_found", "There is no instance with this id.")
}

fn invalid_json(rejection: &JsonRejection) -> ApiError {
    ApiError::new(rejection.status(), "invalid_body", rejection.body_text())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::services::{Deployment, People};
    use axum::body::Body;
    use axum::http::{Method, Request, header};
    use http_body_util::BodyExt;
    use serde_json::Value;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use tower::ServiceExt;

    /// Request (staff) → approval by the creator's supervisor → yes: booking (hr) / no: end.
    const LEAVE: &str = r#"<?xml version="1.0"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:flowy="urn:flowy:bpmn:1" id="D" targetNamespace="t">
<bpmn:process id="P">
<bpmn:laneSet id="LS">
  <bpmn:lane id="L1" flowy:role="staff"><bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>Request</bpmn:flowNodeRef></bpmn:lane>
  <bpmn:lane id="L2" flowy:performer="creator-supervisor"><bpmn:flowNodeRef>Approve</bpmn:flowNodeRef><bpmn:flowNodeRef>Ok</bpmn:flowNodeRef></bpmn:lane>
  <bpmn:lane id="L3" flowy:role="hr"><bpmn:flowNodeRef>Book</bpmn:flowNodeRef><bpmn:flowNodeRef>Done</bpmn:flowNodeRef><bpmn:flowNodeRef>No</bpmn:flowNodeRef></bpmn:lane>
</bpmn:laneSet>
<bpmn:startEvent id="S" />
<bpmn:userTask id="Request" name="Antrag stellen" flowy:element="antrag-stellen" />
<bpmn:userTask id="Approve" name="Antrag freigeben" />
<bpmn:exclusiveGateway id="Ok" name="Freigegeben?" />
<bpmn:userTask id="Book" name="Urlaub eintragen" />
<bpmn:endEvent id="Done" />
<bpmn:endEvent id="No" />
<bpmn:sequenceFlow id="f1" sourceRef="S" targetRef="Request" />
<bpmn:sequenceFlow id="f2" sourceRef="Request" targetRef="Approve" />
<bpmn:sequenceFlow id="f3" sourceRef="Approve" targetRef="Ok" />
<bpmn:sequenceFlow id="yes" name="Ja" sourceRef="Ok" targetRef="Book" />
<bpmn:sequenceFlow id="no" name="Nein" sourceRef="Ok" targetRef="No" />
<bpmn:sequenceFlow id="f4" sourceRef="Book" targetRef="Done" />
</bpmn:process>
</bpmn:definitions>"#;

    /// Everyone may start; HR checks; fixing goes back to whoever started.
    const RETURN: &str = r#"<?xml version="1.0"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:flowy="urn:flowy:bpmn:1" id="D" targetNamespace="t">
<bpmn:process id="P">
<bpmn:laneSet id="LS">
  <bpmn:lane id="L1" flowy:role="everyone"><bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>Fix</bpmn:flowNodeRef></bpmn:lane>
  <bpmn:lane id="L2" flowy:role="hr"><bpmn:flowNodeRef>Check</bpmn:flowNodeRef><bpmn:flowNodeRef>E</bpmn:flowNodeRef></bpmn:lane>
</bpmn:laneSet>
<bpmn:startEvent id="S" />
<bpmn:userTask id="Check" name="Prüfen" />
<bpmn:userTask id="Fix" name="Nachbessern" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="f1" sourceRef="S" targetRef="Check" />
<bpmn:sequenceFlow id="f2" sourceRef="Check" targetRef="Fix" />
<bpmn:sequenceFlow id="f3" sourceRef="Fix" targetRef="E" />
</bpmn:process>
</bpmn:definitions>"#;

    const PROCESS: Uuid = Uuid::from_u128(1);
    const ARCHIVED: Uuid = Uuid::from_u128(2);
    const RETURNS: Uuid = Uuid::from_u128(3);

    struct Fixture {
        app: Router,
        people: Arc<Mutex<People>>,
        pool: sqlx::PgPool,
        /// Deployed versions by process; tests may add their own.
        deployments: Arc<Mutex<HashMap<String, Deployment>>>,
    }

    async fn fixture(options: PgConnectOptions) -> Fixture {
        let pool = flowy_runtime::postgres::connect_with(options, "engine", &crate::MIGRATOR)
            .await
            .expect("test database is reachable");
        let deployment = |id, archived| Deployment {
            call_days: HashMap::new(),
            day_minutes: 480,
            documentation_only: false,
            process_id: id,
            name: "Urlaub".to_owned(),
            owner_role: Some("staff".to_owned()),
            archived,
            visibility: crate::services::Visibility::Public,
            version: 1,
            xml: LEAVE.to_owned(),
            data_fields: Vec::new(),
        };
        let returns = Deployment {
            call_days: HashMap::new(),
            day_minutes: 480,
            documentation_only: false,
            xml: RETURN.to_owned(),
            ..deployment(RETURNS, false)
        };
        let deployments = Arc::new(Mutex::new(HashMap::from([
            (PROCESS.to_string(), deployment(PROCESS, false)),
            (ARCHIVED.to_string(), deployment(ARCHIVED, true)),
            (RETURNS.to_string(), returns),
        ])));
        let people = Arc::new(Mutex::new(People {
            supervisors: HashMap::from([("bob".to_owned(), "carl".to_owned())]),
            deputies: Vec::new(),
            contacts: HashMap::from([(
                "bob".to_owned(),
                crate::services::Contact {
                    name: Some("Bob Bauer".to_owned()),
                    email: Some("bob@example.org".to_owned()),
                },
            )]),
            members: HashMap::from([(
                "staff".to_owned(),
                vec!["bob".to_owned(), "dan".to_owned()],
            )]),
        }));
        let app = router(AppState {
            pool: pool.clone(),
            store: Store::Fixed(deployments.clone()),
            directory: Directory::Fixed(people.clone()),
        });
        Fixture {
            app,
            people,
            pool,
            deployments,
        }
    }

    /// Headers of a caller with the given own roles.
    fn caller(id: &str, roles: &[&str]) -> Vec<(String, String)> {
        let roles = std::iter::once("everyone")
            .chain(roles.iter().copied())
            .collect::<Vec<_>>()
            .join(",");
        vec![
            ("x-user-id".to_owned(), id.to_owned()),
            ("x-user-name".to_owned(), id.to_uppercase()),
            ("x-user-roles".to_owned(), roles),
        ]
    }

    async fn send(
        app: &Router,
        method: Method,
        uri: &str,
        caller: &[(String, String)],
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        for (name, value) in caller {
            request = request.header(name, value);
        }
        let body = match body {
            Some(json) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn tasks(app: &Router, who: &[(String, String)]) -> Vec<Value> {
        let (status, body) = send(app, Method::GET, "/tasks", who, None).await;
        assert_eq!(status, StatusCode::OK);
        body.as_array().unwrap().clone()
    }

    async fn complete(
        app: &Router,
        task: &Value,
        who: &[(String, String)],
        choices: Value,
    ) -> (StatusCode, Value) {
        let uri = format!("/tasks/{}/complete", task["id"].as_str().unwrap());
        send(
            app,
            Method::POST,
            &uri,
            who,
            Some(json!({ "choices": choices })),
        )
        .await
    }

    /// Starts a case of RETURNS as bob and, with `finish`, has HR check and bob fix it.
    async fn returned_case(app: &Router, finish: bool) -> String {
        let bob = caller("bob", &["staff"]);
        let start = Some(json!({ "processId": RETURNS }));
        let (_, instance) = send(app, Method::POST, "/instances", &bob, start).await;
        if finish {
            let hr = caller("hanna", &["hr"]);
            let check = tasks(app, &hr).await.pop().unwrap();
            assert_eq!(
                complete(app, &check, &hr, json!({})).await.0,
                StatusCode::OK
            );
            let fix = tasks(app, &bob).await.pop().unwrap();
            assert_eq!(complete(app, &fix, &bob, json!({})).await.0, StatusCode::OK);
        }
        instance["id"].as_str().unwrap().to_owned()
    }

    /// Moves a case and its tasks to known days, in Berlin time.
    async fn backdate(pool: &sqlx::PgPool, id: &str, start: &str, end: &str) {
        let id: Uuid = id.parse().unwrap();
        for query in [
            "UPDATE instances SET created_at = $2::timestamp AT TIME ZONE 'Europe/Berlin',
                 completed_at = CASE WHEN completed_at IS NULL THEN NULL
                                     ELSE $3::timestamp AT TIME ZONE 'Europe/Berlin' END
             WHERE id = $1",
            "UPDATE tasks SET opened_at = $2::timestamp AT TIME ZONE 'Europe/Berlin',
                 completed_at = CASE WHEN completed_at IS NULL THEN NULL
                                     ELSE $3::timestamp AT TIME ZONE 'Europe/Berlin' END
             WHERE instance_id = $1",
        ] {
            sqlx::query(query)
                .bind(id)
                .bind(start)
                .bind(end)
                .execute(pool)
                .await
                .unwrap();
        }
    }

    #[sqlx::test(migrations = false)]
    async fn flows_learn_how_long_their_cases_and_tasks_really_take(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, pool, .. } = fixture(options).await;
        let nobody = caller("svc", &[]);
        let (status, body) = send(&app, Method::GET, "/internal/run-times", &nobody, None).await;
        assert_eq!(
            (status, body),
            (StatusCode::OK, json!({})),
            "nothing done yet"
        );

        // Monday 9:00 to Thursday 16:00 (31 working hours from 8 to 16), and a
        // case done on a Friday from 9:00 to 17:00 (7 hours).
        let long = returned_case(&app, true).await;
        backdate(&pool, &long, "2026-12-07 09:00", "2026-12-10 16:00").await;
        let quick = returned_case(&app, true).await;
        backdate(&pool, &quick, "2026-12-11 09:00", "2026-12-11 17:00").await;
        // Withdrawn and trashed cases do not count for the flow.
        let withdrawn = returned_case(&app, false).await;
        let bob = caller("bob", &["staff"]);
        let path = format!("/instances/{withdrawn}/cancel");
        assert_eq!(
            send(&app, Method::POST, &path, &bob, Some(json!({})))
                .await
                .0,
            StatusCode::OK
        );
        let trashed = returned_case(&app, true).await;
        backdate(&pool, &trashed, "2026-11-02 09:00", "2026-11-30 09:00").await;
        sqlx::query("UPDATE instances SET deleted_at = now() WHERE id = $1")
            .bind(trashed.parse::<Uuid>().unwrap())
            .execute(&pool)
            .await
            .unwrap();

        let uri = format!("/internal/run-times?process={RETURNS}");
        let (status, body) = send(&app, Method::GET, &uri, &nobody, None).await;
        assert_eq!(status, StatusCode::OK);
        let times = &body[RETURNS.to_string()];
        assert_eq!(
            times["instances"],
            json!({ "days": 2.4, "hours": 19.0, "count": 2 }),
            "{body}"
        );
        assert_eq!(
            times["tasks"]["Check"],
            json!({ "days": 2.4, "hours": 19.0, "count": 2 }),
            "{body}"
        );
        assert_eq!(
            times["tasks"]["Fix"],
            json!({ "days": 2.4, "hours": 19.0, "count": 2 }),
            "{body}"
        );
        // Working hours from 9 to 12: 12 and 3 hours.
        let uri = format!("/internal/run-times?process={RETURNS}&start=09:00&end=12:00");
        let (_, body) = send(&app, Method::GET, &uri, &nobody, None).await;
        assert_eq!(
            body[RETURNS.to_string()]["instances"],
            json!({ "days": 2.5, "hours": 7.5, "count": 2 })
        );
        for wrong in ["start=12:00&end=09:00", "start=9&end=12:00"] {
            let uri = format!("/internal/run-times?{wrong}");
            let (status, _) = send(&app, Method::GET, &uri, &nobody, None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
        }
        let (_, other) = send(
            &app,
            Method::GET,
            &format!("/internal/run-times?process={PROCESS}"),
            &nobody,
            None,
        )
        .await;
        assert_eq!(other, json!({}), "only the asked flow");
        let (status, body) = send(
            &app,
            Method::GET,
            "/internal/run-times?process=x",
            &nobody,
            None,
        )
        .await;
        assert_eq!(
            (status, &body["error"]),
            (StatusCode::BAD_REQUEST, &json!("invalid_query"))
        );
    }

    #[sqlx::test(migrations = false)]
    async fn ended_instances_go_to_the_trash_for_a_week(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, pool, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let carl = caller("carl", &[]);
        let mut admin = caller("root", &[]);
        admin.push(("x-user-admin".to_owned(), "true".to_owned()));
        let start = Some(json!({ "processId": PROCESS }));
        let (_, instance) = send(&app, Method::POST, "/instances", &bob, start).await;
        let id = instance["id"].as_str().unwrap().to_owned();
        let path = format!("/instances/{id}");

        // Running instances stay; ended ones are deleted by admins and the owner role.
        let (status, body) = send(&app, Method::DELETE, &path, &bob, None).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("instance_running"))
        );
        let cancel = format!("{path}/cancel");
        let (status, _) = send(&app, Method::POST, &cancel, &bob, Some(json!({}))).await;
        assert_eq!(status, StatusCode::OK);
        let (_, detail) = send(&app, Method::GET, &path, &bob, None).await;
        assert_eq!(detail["canDelete"], true);
        let (status, _) = send(&app, Method::DELETE, &path, &carl, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(&app, Method::DELETE, &path, &bob, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        // Gone from lists and the detail view, but in the trash.
        let (status, _) = send(&app, Method::GET, &path, &bob, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (_, page) = send(&app, Method::GET, "/instances?scope=visible", &admin, None).await;
        assert_eq!(page["total"], 0);
        let (_, trash) = send(&app, Method::GET, "/trash/instances", &bob, None).await;
        assert_eq!(trash[0]["id"], json!(id));
        assert_eq!(trash[0]["deletedBy"], "bob");
        let (_, trash) = send(&app, Method::GET, "/trash/instances", &carl, None).await;
        assert_eq!(trash, json!([]));

        // Restored, it is back; deleted again and a week old, it is removed for good.
        let restore = format!("{path}/restore");
        let (status, _) = send(&app, Method::POST, &restore, &admin, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = send(&app, Method::GET, &path, &bob, None).await;
        assert_eq!(status, StatusCode::OK);
        send(&app, Method::DELETE, &path, &admin, None).await;
        assert_eq!(db::purge_deleted_instances(&pool).await.unwrap(), 0);
        sqlx::query("UPDATE instances SET deleted_at = now() - interval '8 days'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(db::purge_deleted_instances(&pool).await.unwrap(), 1);
        let (_, trash) = send(&app, Method::GET, "/trash/instances", &admin, None).await;
        assert_eq!(trash, json!([]));
        let (status, _) = send(&app, Method::POST, &restore, &admin, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn tasks_fill_the_data_pool_and_later_tasks_change_it(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture {
            app, deployments, ..
        } = fixture(options).await;
        let field = |key: &str, field_type: &str, options: &[&str]| -> DataField {
            serde_json::from_value(json!({
                "key": key, "label": key.to_uppercase(), "type": field_type, "options": options,
            }))
            .unwrap()
        };
        let xml = LEAVE
            .replace(
                r#"<bpmn:userTask id="Request" name="Antrag stellen" flowy:element="antrag-stellen" />"#,
                r#"<bpmn:userTask id="Request" name="Antrag stellen"><bpmn:extensionElements>
  <flowy:data field="tage" required="true" /><flowy:data field="art" /><flowy:data field="notiz" />
</bpmn:extensionElements></bpmn:userTask>"#,
            )
            .replace(
                r#"<bpmn:userTask id="Approve" name="Antrag freigeben" />"#,
                r#"<bpmn:userTask id="Approve" name="Antrag freigeben"><bpmn:extensionElements>
  <flowy:data field="tage" use="show" /><flowy:data field="art" use="show" />
</bpmn:extensionElements></bpmn:userTask>"#,
            )
            .replace(
                r#"<bpmn:userTask id="Book" name="Urlaub eintragen" />"#,
                r#"<bpmn:userTask id="Book" name="Urlaub eintragen"><bpmn:extensionElements>
  <flowy:data field="tage" required="true" /><flowy:data field="art" /><flowy:data field="gebucht" required="true" />
</bpmn:extensionElements></bpmn:userTask>"#,
            )
            .replace(
                r#"<bpmn:process id="P">"#,
                r#"<bpmn:process id="P"><bpmn:extensionElements><flowy:fixed field="art" /></bpmn:extensionElements>"#,
            );
        let process = Uuid::from_u128(77);
        deployments.lock().unwrap().insert(
            process.to_string(),
            Deployment {
                call_days: HashMap::new(),
                day_minutes: 480,
                documentation_only: false,
                process_id: process,
                name: "Urlaub mit Daten".to_owned(),
                owner_role: Some("staff".to_owned()),
                archived: false,
                visibility: crate::services::Visibility::Public,
                version: 1,
                xml,
                data_fields: vec![
                    field("tage", "number", &[]),
                    field("art", "choice", &["Urlaub", "Sonderurlaub"]),
                    field("notiz", "long-text", &[]),
                    field("gebucht", "yes-no", &[]),
                ],
            },
        );
        let bob = caller("bob", &["staff"]);
        let carl = caller("carl", &[]);
        let hanna = caller("hanna", &["hr"]);
        let start = Some(json!({ "processId": process }));
        let (_, instance) = send(&app, Method::POST, "/instances", &bob, start).await;
        let id = instance["id"].as_str().unwrap().to_owned();
        let request = tasks(&app, &bob).await.remove(0);
        assert_eq!(request["values"], json!({}));
        assert_eq!(
            request["fields"][0],
            json!({ "key": "tage", "label": "TAGE", "type": "number", "use": "enter", "required": true, "fixed": false })
        );
        let finish = |task: &Value, who: Vec<(String, String)>, body: Value| {
            let uri = format!("/tasks/{}/complete", task["id"].as_str().unwrap());
            let app = app.clone();
            async move { send(&app, Method::POST, &uri, &who, Some(body)).await }
        };

        // Required, fitting and known: every value is checked.
        let (status, body) = finish(
            &request,
            bob.clone(),
            json!({ "values": { "art": "Urlaub" } }),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("missing_value"))
        );
        assert_eq!(body["details"]["keys"], json!(["tage"]));
        let (_, body) = finish(
            &request,
            bob.clone(),
            json!({ "values": { "tage": 3, "art": "Kur" } }),
        )
        .await;
        assert_eq!(
            (body["error"].clone(), body["details"]["key"].clone()),
            (json!("invalid_value"), json!("art"))
        );
        let (_, body) = finish(
            &request,
            bob.clone(),
            json!({ "values": { "tage": 3, "betrag": 1 } }),
        )
        .await;
        assert_eq!(body["error"], "unknown_field");
        let (status, _) = finish(
            &request,
            bob.clone(),
            json!({ "values": { "tage": 3, "art": "Urlaub", "notiz": "  " } }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let approval = tasks(&app, &carl).await.remove(0);
        assert_eq!(approval["values"], json!({ "tage": 3, "art": "Urlaub" }));
        let (status, _) = finish(
            &approval,
            carl.clone(),
            json!({ "choices": { "Ok": "yes" } }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // A later task with the same key changes the value; the old one stays in the history.
        let booking = tasks(&app, &hanna).await.remove(0);
        let (_, body) = finish(
            &booking,
            hanna.clone(),
            json!({ "values": { "tage": null } }),
        )
        .await;
        assert_eq!(body["details"]["keys"], json!(["tage", "gebucht"]));
        let (status, _) = finish(
            &booking,
            hanna.clone(),
            json!({ "values": { "tage": 4, "gebucht": true } }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (_, detail) = send(&app, Method::GET, &format!("/instances/{id}"), &bob, None).await;
        // Every field of the version, also the empty "notiz".
        let keys: Vec<&str> = detail["dataFields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, ["tage", "art", "notiz", "gebucht"]);
        assert_eq!(detail["dataFields"][1]["fixed"], true);
        let pool: Vec<(Value, Value, Value)> = detail["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| {
                (
                    value["key"].clone(),
                    value["value"].clone(),
                    value["changedBy"].clone(),
                )
            })
            .collect();
        assert_eq!(pool.len(), 3);
        assert!(pool.contains(&(json!("art"), json!("Urlaub"), json!("bob"))));
        assert!(pool.contains(&(json!("tage"), json!(4), json!("hanna"))));
        assert!(pool.contains(&(json!("gebucht"), json!(true), json!("hanna"))));
        let completions: Vec<&Value> = detail["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "task_completed")
            .collect();
        assert_eq!(
            completions[0]["details"]["values"],
            json!([
                { "key": "tage", "label": "TAGE", "type": "number", "value": 3, "previous": null },
                { "key": "art", "label": "ART", "type": "choice", "value": "Urlaub", "previous": null }
            ])
        );
        assert_eq!(completions[1]["details"]["values"], json!([]));
        assert_eq!(
            completions[2]["details"]["values"],
            json!([
                { "key": "tage", "label": "TAGE", "type": "number", "value": 4, "previous": 3 },
                { "key": "gebucht", "label": "GEBUCHT", "type": "yes-no", "value": true, "previous": null }
            ])
        );
    }

    #[test]
    fn instances_are_named_after_flow_creator_and_date() {
        let date = time::Date::from_calendar_date(2026, time::Month::March, 5).unwrap();
        let person = |id: &str, name: Option<&str>| Identity {
            user_id: id.to_owned(),
            email: None,
            name: name.map(str::to_owned),
            groups: Vec::new(),
            roles: Vec::new(),
            is_admin: false,
            key_scopes: None,
        };
        let bob = person("bob", Some("Bob"));
        let named = |chosen: Option<&str>, user: &Identity| {
            instance_name(chosen, "Laptop bestellen", user, date)
        };
        assert_eq!(
            named(None, &bob).unwrap(),
            "Laptop bestellen - Bob 05.03.2026"
        );
        assert_eq!(
            named(Some("  "), &bob).unwrap(),
            "Laptop bestellen - Bob 05.03.2026"
        );
        assert_eq!(
            named(Some(" Laptop für Ana "), &bob).unwrap(),
            "Laptop für Ana"
        );
        let too_long = "x".repeat(201);
        assert_eq!(
            named(Some(&too_long), &bob).unwrap_err().code(),
            "invalid_name"
        );
        // Without a name, the id stands in.
        let carl = person("carl", None);
        assert_eq!(
            named(None, &carl).unwrap(),
            "Laptop bestellen - carl 05.03.2026"
        );
    }

    #[sqlx::test(migrations = false)]
    async fn the_creator_the_owner_role_and_admins_rename_instances(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let carl = caller("carl", &[]);
        let start = Some(json!({ "processId": PROCESS, "name": "Urlaub Ostern" }));
        let (status, instance) = send(&app, Method::POST, "/instances", &bob, start).await;
        assert_eq!(
            (status, instance["name"].clone()),
            (StatusCode::CREATED, json!("Urlaub Ostern"))
        );
        let uri = format!("/instances/{}", instance["id"].as_str().unwrap());
        let rename = |name: &str| Some(json!({ "name": name }));

        // Carl approves, but may not rename.
        let request = tasks(&app, &bob).await;
        complete(&app, &request[0], &bob, json!({})).await;
        let (status, detail) = send(&app, Method::GET, &uri, &carl, None).await;
        assert_eq!(
            (status, detail["canRename"].clone()),
            (StatusCode::OK, json!(false))
        );
        let (status, _) = send(&app, Method::PATCH, &uri, &carl, rename("Mine")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, renamed) = send(
            &app,
            Method::PATCH,
            &uri,
            &bob,
            rename(" Urlaub Pfingsten "),
        )
        .await;
        assert_eq!(
            (
                status,
                renamed["name"].clone(),
                renamed["canRename"].clone()
            ),
            (StatusCode::OK, json!("Urlaub Pfingsten"), json!(true))
        );
        let event = renamed["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "renamed")
            .unwrap()
            .clone();
        assert_eq!(
            event["details"],
            json!({ "name": "Urlaub Pfingsten", "previous": "Urlaub Ostern" })
        );
        let (status, _) = send(&app, Method::PATCH, &uri, &bob, rename("")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        // The list finds it by its name.
        let (_, list) = send(
            &app,
            Method::GET,
            "/instances?scope=mine&text=pfingsten",
            &bob,
            None,
        )
        .await;
        assert_eq!(list["total"], 1);
    }

    #[test]
    fn call_tasks_without_a_name_show_their_flow() {
        let call = |name: Option<&str>| CallRef {
            process_id: Some(Uuid::nil()),
            process_name: name.map(str::to_owned),
        };
        let own = "Laptop bestellen".to_owned();
        let named = task_name(own.clone(), Some(&own), Some(&call(Some("Laptop"))));
        assert_eq!(named, "Laptop bestellen");
        let unnamed = task_name(
            "Activity_1qyoy7s".to_owned(),
            None,
            Some(&call(Some("Laptop"))),
        );
        assert_eq!(unnamed, "Laptop");
        // A secret or unknown flow has no name to show; a task without a call keeps its own.
        let hidden = task_name("Activity_1qyoy7s".to_owned(), None, Some(&call(None)));
        assert_eq!(hidden, "Activity_1qyoy7s");
        assert_eq!(task_name("Request".to_owned(), None, None), "Request");
    }

    #[sqlx::test(migrations = false)]
    async fn members_of_the_role_and_admins_assign_role_tasks(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture {
            app, people, pool, ..
        } = fixture(options).await;
        let directory = Directory::Fixed(people);
        let bob = caller("bob", &["staff"]);
        let dan = caller("dan", &["staff"]);
        let erin = caller("erin", &["everyone"]);
        let mut admin = caller("root", &[]);
        admin.push(("x-user-admin".to_owned(), "true".to_owned()));
        let start = Some(json!({ "processId": PROCESS }));
        send(&app, Method::POST, "/instances", &bob, start).await;
        notifications(&pool, &directory).await;
        let request = tasks(&app, &bob).await;
        let uri = format!("/tasks/{}/assignment", request[0]["id"].as_str().unwrap());
        let to = |user: Option<&str>| Some(json!({ "userId": user }));

        // Dan gives it to Bob: Bob hears about it, sees it as his, Dan too.
        assert_eq!(
            send(&app, Method::PUT, &uri, &dan, to(Some("bob"))).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(tasks(&app, &bob).await[0]["assignedTo"], "bob");
        assert_eq!(tasks(&app, &dan).await[0]["assignedTo"], "bob");
        let sent = notifications(&pool, &directory).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].users, ["bob"]);
        assert_eq!(sent[0].title.de, "Dir zugewiesen: Antrag stellen");

        // Only to members of the role, only by them and admins.
        let (status, body) = send(&app, Method::PUT, &uri, &dan, to(Some("carl"))).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("not_in_role"))
        );
        assert_eq!(
            send(&app, Method::PUT, &uri, &erin, to(Some("dan")))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(&app, Method::PUT, &uri, &admin, to(None)).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(tasks(&app, &bob).await[0]["assignedTo"], Value::Null);

        // Taking it oneself is not news.
        assert_eq!(
            send(&app, Method::PUT, &uri, &dan, to(Some("dan"))).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(notifications(&pool, &directory).await.len(), 0);

        // Bob may still complete it; the history keeps every assignment.
        let (status, done) = complete(&app, &request[0], &bob, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        let detail = format!("/instances/{}", done["id"].as_str().unwrap());
        let (_, done) = send(&app, Method::GET, &detail, &bob, None).await;
        let assigned: Vec<Value> = done["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "assigned")
            .map(|event| event["details"].clone())
            .collect();
        assert_eq!(
            assigned,
            [
                json!({ "to": "bob", "previous": null }),
                json!({ "to": null, "previous": "bob" }),
                json!({ "to": "dan", "previous": null }),
            ]
        );
        // A task of a person cannot be assigned.
        let approve = tasks(&app, &caller("carl", &[])).await;
        let uri = format!("/tasks/{}/assignment", approve[0]["id"].as_str().unwrap());
        let (status, body) = send(&app, Method::PUT, &uri, &admin, to(Some("bob"))).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("not_assignable"))
        );
    }

    #[sqlx::test(migrations = false)]
    async fn a_role_once_involved_keeps_seeing_the_instance(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let dan = caller("dan", &["staff"]);
        let erin = caller("erin", &["everyone"]);
        let start = Some(json!({ "processId": PROCESS }));
        let (_, instance) = send(&app, Method::POST, "/instances", &bob, start).await;
        let uri = format!("/instances/{}", instance["id"].as_str().unwrap());
        let request = tasks(&app, &bob).await;
        assert_eq!(
            complete(&app, &request[0], &bob, json!({})).await.0,
            StatusCode::OK
        );

        // Bob did the staff task; Dan, also staff, did nothing and still sees it.
        assert_eq!(
            send(&app, Method::GET, &uri, &dan, None).await.0,
            StatusCode::OK
        );
        for scope in ["visible", "involved"] {
            let list = format!("/instances?scope={scope}");
            assert_eq!(
                send(&app, Method::GET, &list, &dan, None).await.1["total"],
                1,
                "{scope}"
            );
        }
        // Someone whose role never had a task here does not.
        assert_eq!(
            send(&app, Method::GET, &uri, &erin, None).await.0,
            StatusCode::NOT_FOUND
        );
        let list = send(&app, Method::GET, "/instances?scope=visible", &erin, None)
            .await
            .1;
        assert_eq!(list["total"], 0);
    }

    #[sqlx::test(migrations = false)]
    async fn the_creators_supervisor_or_a_deputy_approves(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, people, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let carl = caller("carl", &[]);
        let dora = caller("dora", &[]);
        let hr = caller("hanna", &["hr"]);
        let start = || Some(json!({ "processId": PROCESS }));

        // Only the start lane's role starts, and only with a supervisor.
        let (status, body) = send(&app, Method::POST, "/instances", &carl, start()).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::FORBIDDEN, json!("may_not_start"))
        );
        let dan = caller("dan", &["staff"]);
        let (status, body) = send(&app, Method::POST, "/instances", &dan, start()).await;
        assert_eq!(body["error"], "no_supervisor", "{status}");

        let (status, instance) = send(&app, Method::POST, "/instances", &bob, start()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(instance["process"]["name"], "Urlaub");
        assert_eq!(instance["startedBy"], json!({ "id": "bob", "name": "BOB" }));
        assert_eq!(instance["tasks"][0]["name"], "Antrag stellen");
        assert_eq!(instance["tasks"][0]["role"], "staff");

        let request = tasks(&app, &bob).await;
        assert_eq!(request.len(), 1);
        assert_eq!(request[0]["element"], "antrag-stellen");
        assert_eq!(request[0]["decisions"], json!([]));
        let (status, instance) = complete(&app, &request[0], &bob, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(instance["tasks"][0]["assignee"], "carl");

        // The approval is Carl's, not the creator's and not a role's.
        assert_eq!(tasks(&app, &bob).await, Vec::<Value>::new());
        let approval = tasks(&app, &carl).await;
        assert_eq!(approval.len(), 1);
        assert_eq!(approval[0]["onBehalfOf"], Value::Null);
        let decision = &approval[0]["decisions"][0];
        assert_eq!(decision["gateway"], "Ok");
        assert_eq!(
            decision["options"][0],
            json!({ "flow": "yes", "name": "Ja" })
        );

        // Deputies of Carl see it, the creator never; Carl's supervisor does not.
        people
            .lock()
            .unwrap()
            .supervisors
            .insert("carl".to_owned(), "lea".to_owned());
        people.lock().unwrap().deputies = vec![
            ("carl".to_owned(), "dora".to_owned()),
            ("carl".to_owned(), "bob".to_owned()),
        ];
        let for_dora = tasks(&app, &dora).await;
        assert_eq!(for_dora.len(), 1);
        assert_eq!(for_dora[0]["onBehalfOf"], "carl");
        assert_eq!(tasks(&app, &bob).await, Vec::<Value>::new());
        for outsider in [caller("lea", &[]), bob.clone()] {
            let (status, body) =
                complete(&app, &approval[0], &outsider, json!({ "Ok": "yes" })).await;
            assert_eq!(
                (status, body["error"].clone()),
                (StatusCode::FORBIDDEN, json!("not_your_task"))
            );
        }

        // The path is chosen when completing.
        let (status, body) = complete(&app, &approval[0], &dora, json!({})).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("choice_required"))
        );
        assert_eq!(body["details"][0]["gateway"], "Ok");
        let (status, body) = complete(&app, &approval[0], &dora, json!({ "Ok": "f1" })).await;
        assert_eq!(body["error"], "invalid_choice", "{status}");
        let (status, instance) = complete(&app, &approval[0], &dora, json!({ "Ok": "yes" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(instance["tasks"][0]["role"], "hr");
        let (status, body) = complete(&app, &approval[0], &carl, json!({ "Ok": "yes" })).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("task_completed"))
        );

        let booking = tasks(&app, &hr).await;
        let (_, instance) = complete(&app, &booking[0], &hr, json!({})).await;
        assert!(instance["completedAt"].is_string());
        assert_eq!(instance["tasks"], json!([]));

        // The creator's list and the event log.
        let (_, page) = send(&app, Method::GET, "/instances", &bob, None).await;
        assert_eq!(page["total"], 1);
        let mine = &page["items"];
        let uri = format!("/instances/{}", mine[0]["id"].as_str().unwrap());
        let (status, detail) = send(&app, Method::GET, &uri, &bob, None).await;
        assert_eq!(status, StatusCode::OK);
        let kinds: Vec<_> = detail["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["kind"].clone())
            .collect();
        assert_eq!(
            kinds,
            [
                "started",
                "task_opened",
                "task_completed",
                "task_opened",
                "task_completed",
                "task_opened",
                "task_completed",
                "completed",
            ]
        );
        let approved = &detail["events"][4];
        assert_eq!(approved["actor"], "dora");
        assert_eq!(
            approved["details"],
            json!({
                "choices": { "Ok": "yes" },
                "onBehalfOf": "carl",
                "comment": null,
                "passed": ["Ok"],
                "flows": ["f3", "yes"],
                "values": [],
            })
        );
        assert_eq!(detail["tasks"].as_array().unwrap().len(), 3);
        // Where it stands: all done, nothing active.
        assert_eq!(detail["progress"]["active"], json!([]));
        assert_eq!(
            detail["progress"]["done"],
            json!(["S", "Ok", "Done", "Request", "Approve", "Book"])
        );
        assert_eq!(
            detail["progress"]["flows"],
            json!(["f1", "f2", "f3", "yes", "f4"])
        );
        let (status, xml) = send(&app, Method::GET, &format!("{uri}/diagram"), &bob, None).await;
        assert_eq!(
            (status, xml),
            (StatusCode::OK, Value::Null),
            "XML is not JSON"
        );
        // Dora completed a task, so she sees it; an outsider does not.
        let (status, _) = send(&app, Method::GET, &uri, &dora, None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(&app, Method::GET, &uri, &caller("eve", &[]), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn api_keys_need_the_scope_work(_: PgPoolOptions, options: PgConnectOptions) {
        let Fixture { app, .. } = fixture(options).await;
        let with_scopes = |scopes: &str| {
            let mut bob = caller("bob", &["staff"]);
            bob.push(("x-key-scopes".to_owned(), scopes.to_owned()));
            bob
        };
        let start = json!({ "processId": PROCESS });
        let (status, json) = send(
            &app,
            Method::POST,
            "/instances",
            &with_scopes("read,model"),
            Some(start.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(json["error"], "scope_missing");
        let (status, json) = send(&app, Method::GET, "/tasks", &with_scopes("read"), None).await;
        assert_eq!(status, StatusCode::OK, "{json}");

        let work = with_scopes("read,work");
        let (status, json) = send(&app, Method::POST, "/instances", &work, Some(start)).await;
        assert_eq!(status, StatusCode::CREATED, "{json}");
        let (status, json) = complete(&app, &tasks(&app, &work).await[0], &work, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{json}");
    }

    #[sqlx::test(migrations = false)]
    async fn rejecting_ends_the_instance(_: PgPoolOptions, options: PgConnectOptions) {
        let Fixture { app, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let carl = caller("carl", &[]);
        send(
            &app,
            Method::POST,
            "/instances",
            &bob,
            Some(json!({ "processId": PROCESS })),
        )
        .await;
        complete(&app, &tasks(&app, &bob).await[0], &bob, json!({})).await;
        let (_, instance) = complete(
            &app,
            &tasks(&app, &carl).await[0],
            &carl,
            json!({ "Ok": "no" }),
        )
        .await;
        assert!(instance["completedAt"].is_string());
        assert_eq!(
            tasks(&app, &caller("hanna", &["hr"])).await,
            Vec::<Value>::new()
        );
    }

    #[sqlx::test(migrations = false)]
    async fn flows_only_documented_are_not_started(_: PgPoolOptions, options: PgConnectOptions) {
        let Fixture {
            app, deployments, ..
        } = fixture(options).await;
        deployments
            .lock()
            .unwrap()
            .get_mut(&PROCESS.to_string())
            .unwrap()
            .documentation_only = true;
        let bob = caller("bob", &["staff"]);
        let start = Some(json!({ "processId": PROCESS }));
        let (status, body) = send(&app, Method::POST, "/instances", &bob, start).await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("documentation_only")),
            "issue #153"
        );
    }

    #[sqlx::test(migrations = false)]
    async fn refuses_archived_unknown_and_malformed(_: PgPoolOptions, options: PgConnectOptions) {
        let Fixture { app, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let (status, body) = send(
            &app,
            Method::POST,
            "/instances",
            &bob,
            Some(json!({ "processId": ARCHIVED })),
        )
        .await;
        assert_eq!(
            (status, body["error"].clone()),
            (StatusCode::CONFLICT, json!("process_archived"))
        );
        let unknown = Some(json!({ "processId": Uuid::from_u128(9) }));
        let (status, _) = send(&app, Method::POST, "/instances", &bob, unknown).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(&app, Method::POST, "/instances", &bob, Some(json!({}))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let (status, _) = send(&app, Method::GET, "/tasks", &[], None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = send(
            &app,
            Method::POST,
            "/tasks/nope/complete",
            &bob,
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test(migrations = false)]
    async fn comments_look_ahead_and_filtered_lists(_: PgPoolOptions, options: PgConnectOptions) {
        let Fixture { app, people, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let carl = caller("carl", &[]);
        let hanna = caller("hanna", &["hr"]);
        let admin = vec![
            ("x-user-id".to_owned(), "root".to_owned()),
            ("x-user-roles".to_owned(), "everyone".to_owned()),
            ("x-user-admin".to_owned(), "true".to_owned()),
        ];
        people
            .lock()
            .unwrap()
            .supervisors
            .insert("dan".to_owned(), "carl".to_owned());
        let start = Some(json!({ "processId": PROCESS }));
        send(&app, Method::POST, "/instances", &bob, start.clone()).await;
        let dan = caller("dan", &["staff"]);
        send(&app, Method::POST, "/instances", &dan, start).await;

        // Before the request is done, Carl and HR already see what comes.
        let (status, coming) = send(&app, Method::GET, "/tasks/upcoming", &carl, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            coming.as_array().unwrap().len(),
            2,
            "one approval per report"
        );
        assert_eq!(coming[0]["name"], "Antrag freigeben");
        assert_eq!(coming[0]["asSupervisor"], true);
        assert_eq!(coming[0]["condition"], Value::Null);
        assert_eq!(coming[0]["waitingFor"], json!(["Antrag stellen"]));
        let (_, coming) = send(&app, Method::GET, "/tasks/upcoming", &hanna, None).await;
        assert_eq!(coming[0]["name"], "Urlaub eintragen");
        assert_eq!(
            coming[0]["condition"],
            json!({ "gateway": "Ok", "decision": "Freigegeben?", "path": "Ja" })
        );
        let (_, coming) = send(&app, Method::GET, "/tasks/upcoming", &bob, None).await;
        assert_eq!(coming, json!([]));

        // A comment goes with the completion; too long is refused.
        let request = tasks(&app, &bob).await;
        let request = request
            .iter()
            .find(|t| t["startedBy"]["id"] == "bob")
            .unwrap();
        let uri = format!("/tasks/{}/complete", request["id"].as_str().unwrap());
        let long = Some(json!({ "comment": "x".repeat(2001) }));
        let (status, body) = send(&app, Method::POST, &uri, &bob, long).await;
        assert_eq!(body["error"], "invalid_comment", "{status}");
        let comment = Some(json!({ "comment": "  Bitte bis Freitag  " }));
        let (status, instance) = send(&app, Method::POST, &uri, &bob, comment).await;
        assert_eq!(status, StatusCode::OK);
        let detail_uri = format!("/instances/{}", instance["id"].as_str().unwrap());
        let (_, detail) = send(&app, Method::GET, &detail_uri, &bob, None).await;
        assert_eq!(detail["tasks"][0]["comment"], "Bitte bis Freitag");
        assert_eq!(
            detail["events"][2]["details"]["comment"],
            "Bitte bis Freitag"
        );

        // Lists: mine, involved, visible; filters and paging.
        let list = |who: Vec<(String, String)>, query: &'static str| {
            let app = app.clone();
            async move {
                send(
                    &app,
                    Method::GET,
                    &format!("/instances?{query}"),
                    &who,
                    None,
                )
                .await
                .1
            }
        };
        assert_eq!(list(bob.clone(), "").await["total"], 1);
        assert_eq!(list(carl.clone(), "scope=mine").await["total"], 0);
        let involved = list(carl.clone(), "scope=involved").await;
        assert_eq!(involved["total"], 1, "the approval waits for Carl");
        assert_eq!(involved["items"][0]["tasks"][0]["name"], "Antrag freigeben");
        assert_eq!(list(hanna.clone(), "scope=visible").await["total"], 0);
        assert_eq!(
            list(bob.clone(), "scope=visible").await["total"],
            2,
            "owner role staff"
        );
        assert_eq!(list(admin.clone(), "scope=visible").await["total"], 2);
        assert_eq!(
            list(admin.clone(), "scope=visible&status=completed").await["total"],
            0
        );
        assert_eq!(list(admin.clone(), "scope=visible&q=DAN").await["total"], 1);
        assert_eq!(
            list(admin.clone(), "scope=visible&q=urla").await["total"],
            2
        );
        assert_eq!(
            list(admin.clone(), "scope=visible&q=100%25").await["total"],
            0
        );
        let page = list(admin.clone(), "scope=visible&limit=1&offset=1").await;
        assert_eq!(
            (
                page["total"].clone(),
                page["items"].as_array().unwrap().len()
            ),
            (json!(2), 1)
        );
        let other = format!("scope=visible&processId={}", Uuid::from_u128(7));
        let (_, empty) = send(
            &app,
            Method::GET,
            &format!("/instances?{other}"),
            &admin,
            None,
        )
        .await;
        assert_eq!(empty["total"], 0);
        let (status, _) = send(
            &app,
            Method::GET,
            "/instances?scope=everything",
            &admin,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Counts per version of one process.
        let uri = format!("/instances/stats?processId={PROCESS}");
        let (_, stats) = send(&app, Method::GET, &uri, &admin, None).await;
        assert_eq!(
            stats,
            json!([{ "version": 1, "running": 2, "completed": 0 }])
        );
        let (_, stats) = send(&app, Method::GET, &uri, &hanna, None).await;
        assert_eq!(stats, json!([]));
    }

    #[sqlx::test(migrations = false)]
    async fn tasks_of_everyone_go_back_to_whoever_started(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, people, .. } = fixture(options).await;
        // Bob has no own role: "everyone" may start.
        let bob = caller("bob", &[]);
        let carl = caller("carl", &[]);
        let dora = caller("dora", &[]);
        let hanna = caller("hanna", &["hr"]);
        people.lock().unwrap().deputies = vec![("bob".to_owned(), "dora".to_owned())];
        let start = Some(json!({ "processId": RETURNS }));
        let (status, _) = send(&app, Method::POST, "/instances", &bob, start).await;
        assert_eq!(status, StatusCode::CREATED);

        // Fixing comes back to Bob, and only to him.
        let (_, coming) = send(&app, Method::GET, "/tasks/upcoming", &bob, None).await;
        assert_eq!(coming[0]["name"], "Nachbessern");
        assert_eq!(
            (coming[0]["asCreator"].clone(), coming[0]["role"].clone()),
            (json!(true), Value::Null)
        );
        let (_, coming) = send(&app, Method::GET, "/tasks/upcoming", &carl, None).await;
        assert_eq!(coming, json!([]));
        complete(&app, &tasks(&app, &hanna).await[0], &hanna, json!({})).await;

        let fix = tasks(&app, &bob).await;
        assert_eq!(fix.len(), 1);
        assert_eq!(
            (fix[0]["assignee"].clone(), fix[0]["role"].clone()),
            (json!("bob"), Value::Null)
        );
        assert_eq!(
            tasks(&app, &carl).await,
            Vec::<Value>::new(),
            "not for everyone"
        );
        assert_eq!(
            tasks(&app, &dora).await,
            Vec::<Value>::new(),
            "no deputies for creator tasks"
        );
        for other in [carl, dora] {
            let (status, _) = complete(&app, &fix[0], &other, json!({})).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
        let (status, instance) = complete(&app, &fix[0], &bob, json!({})).await;
        assert_eq!(status, StatusCode::OK);
        assert!(instance["completedAt"].is_string());
    }

    #[sqlx::test(migrations = false)]
    async fn whoever_started_withdraws_owners_and_admins_cancel(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let carl = caller("carl", &[]);
        let start = || Some(json!({ "processId": PROCESS }));
        let (_, first) = send(&app, Method::POST, "/instances", &bob, start()).await;
        let first = first["id"].as_str().unwrap().to_owned();
        complete(&app, &tasks(&app, &bob).await[0], &bob, json!({})).await;
        let cancel = |id: &str| format!("/instances/{id}/cancel");

        // The approver sees it but may not end it; strangers do not even see it.
        let (status, body) =
            send(&app, Method::POST, &cancel(&first), &carl, Some(json!({}))).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::FORBIDDEN, Some("not_allowed"))
        );
        let dora = caller("dora", &[]);
        let (status, _) = send(&app, Method::POST, &cancel(&first), &dora, Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (_, seen) = send(
            &app,
            Method::GET,
            &format!("/instances/{first}"),
            &carl,
            None,
        )
        .await;
        assert_eq!(seen["canCancel"], json!(false));

        // Whoever started withdraws; the open task is gone, the history says why.
        let (_, seen) = send(
            &app,
            Method::GET,
            &format!("/instances/{first}"),
            &bob,
            None,
        )
        .await;
        assert_eq!(seen["canCancel"], json!(true));
        let (status, instance) = send(
            &app,
            Method::POST,
            &cancel(&first),
            &bob,
            Some(json!({ "comment": "  Doch nicht nötig " })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(instance["status"], json!("withdrawn"));
        assert_eq!(instance["canCancel"], json!(false));
        assert!(instance["completedAt"].is_string());
        assert_eq!(instance["tasks"].as_array().unwrap().len(), 1);
        let last = instance["events"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(last["kind"], json!("withdrawn"));
        assert_eq!(last["details"]["comment"], json!("Doch nicht nötig"));
        assert_eq!(last["details"]["openTasks"], json!(["Approve"]));
        assert_eq!(tasks(&app, &carl).await, Vec::<Value>::new());
        let (status, body) = send(&app, Method::POST, &cancel(&first), &bob, Some(json!({}))).await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::CONFLICT, Some("instance_ended"))
        );
        let (_, list) = send(
            &app,
            Method::GET,
            "/instances?scope=mine&status=running",
            &bob,
            None,
        )
        .await;
        assert_eq!(list["total"], json!(0));

        // A member of the owner role and an admin cancel instances of others.
        let erin = caller("erin", &["staff"]);
        let mut admin = caller("root", &[]);
        admin.push(("x-user-admin".to_owned(), "true".to_owned()));
        for who in [&erin, &admin] {
            let (_, started) = send(&app, Method::POST, "/instances", &bob, start()).await;
            let id = started["id"].as_str().unwrap().to_owned();
            let (status, instance) =
                send(&app, Method::POST, &cancel(&id), who, Some(json!({}))).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(instance["status"], json!("cancelled"));
            assert_eq!(instance["tasks"], json!([]));
        }
        let (_, list) = send(
            &app,
            Method::GET,
            "/instances?scope=mine&status=completed",
            &bob,
            None,
        )
        .await;
        let statuses: Vec<&str> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["status"].as_str())
            .collect();
        assert_eq!(statuses, ["cancelled", "cancelled", "withdrawn"]);
    }

    /// What the notifier would send now; then the outbox is empty, as after sending.
    async fn notifications(
        pool: &sqlx::PgPool,
        directory: &Directory,
    ) -> Vec<crate::notifier::Notification> {
        let mut transaction = pool.begin().await.unwrap();
        let rows = db::pending_outbox(&mut transaction, 100).await.unwrap();
        let mut messages = Vec::new();
        for row in &rows {
            messages.extend(crate::notifier::notification(row, directory).await.unwrap());
        }
        let ids: Vec<i64> = rows.iter().map(|row| row.event_id).collect();
        db::remove_outbox(&mut transaction, &ids).await.unwrap();
        transaction.commit().await.unwrap();
        messages
    }

    #[sqlx::test(migrations = false)]
    async fn new_tasks_and_ended_instances_reach_notify(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture {
            app, people, pool, ..
        } = fixture(options).await;
        people
            .lock()
            .unwrap()
            .deputies
            .push(("carl".to_owned(), "dora".to_owned()));
        let directory = Directory::Fixed(people);
        let bob = caller("bob", &["staff"]);
        let start = || Some(json!({ "processId": PROCESS }));

        // A task of a role: its members, but not whoever started.
        let (_, first) = send(&app, Method::POST, "/instances", &bob, start()).await;
        let first = first["id"].as_str().unwrap().to_owned();
        let sent = notifications(&pool, &directory).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].roles.clone(), sent[0].except.clone()),
            (vec!["staff".to_owned()], vec!["bob".to_owned()])
        );
        assert_eq!(sent[0].title.de, "Neue Aufgabe: Antrag stellen");
        assert_eq!(sent[0].body.de, "Urlaub · gestartet von BOB");
        // In every language; notify picks each reader's (issue #78).
        assert_eq!(sent[0].title.en, "New task: Antrag stellen");
        assert_eq!(sent[0].body.en, "Urlaub · started by BOB");
        assert_eq!(sent[0].url, "/#tasks");

        // An approval: the supervisor and their deputy.
        complete(&app, &tasks(&app, &bob).await[0], &bob, json!({})).await;
        let sent = notifications(&pool, &directory).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].users, ["carl", "dora"]);
        assert_eq!(sent[0].title.de, "Neue Aufgabe: Antrag freigeben");

        // Whoever withdraws hears nothing about it.
        send(
            &app,
            Method::POST,
            &format!("/instances/{first}/cancel"),
            &bob,
            Some(json!({})),
        )
        .await;
        assert_eq!(notifications(&pool, &directory).await, Vec::new());

        // Cancelled by an admin: whoever started hears it, with the reason.
        let (_, second) = send(&app, Method::POST, "/instances", &bob, start()).await;
        let second = second["id"].as_str().unwrap().to_owned();
        let mut admin = caller("root", &[]);
        admin.push(("x-user-admin".to_owned(), "true".to_owned()));
        let body = Some(json!({ "comment": "Doppelt" }));
        send(
            &app,
            Method::POST,
            &format!("/instances/{second}/cancel"),
            &admin,
            body,
        )
        .await;
        let sent = notifications(&pool, &directory).await;
        // The task opened at the start is gone, so only the cancellation is left.
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].users, ["bob"]);
        assert_eq!(sent[0].title.de, "Vorgang abgebrochen: Urlaub");
        assert_eq!(sent[0].body.de, "Grund: Doppelt");
        assert_eq!(
            (sent[0].title.en.as_str(), sent[0].body.en.as_str()),
            ("Case cancelled: Urlaub", "Reason: Doppelt")
        );
        assert_eq!(sent[0].url, format!("/#instance?id={second}"));
    }

    #[sqlx::test(migrations = false)]
    async fn tasks_are_due_after_their_working_days_and_remind_once(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture {
            app,
            people,
            pool,
            deployments,
        } = fixture(options).await;
        people
            .lock()
            .unwrap()
            .deputies
            .push(("carl".to_owned(), "dora".to_owned()));
        let directory = Directory::Fixed(people);
        // Request 1.5 working days, the approval 4 hours, booking none (ADR 22);
        // due dates round up to whole working days (issue #151): 2 and 1.
        let xml = LEAVE
            .replace(
                r#"name="Antrag stellen""#,
                r#"name="Antrag stellen" flowy:duration="1.5""#,
            )
            .replace(
                r#"name="Antrag freigeben""#,
                r#"name="Antrag freigeben" flowy:duration="PT4H""#,
            );
        deployments
            .lock()
            .unwrap()
            .get_mut(&PROCESS.to_string())
            .unwrap()
            .xml = xml;
        let bob = caller("bob", &["staff"]);
        let settings = crate::due::Settings {
            time_zone: "Europe/Berlin".to_owned(),
            hour: 0,
        };
        let today = db::today(&mut pool.acquire().await.unwrap(), "Europe/Berlin")
            .await
            .unwrap();
        let day = |date: time::Date| date.to_string();

        let start = Some(json!({ "processId": PROCESS }));
        let (_, instance) = send(&app, Method::POST, "/instances", &bob, start).await;
        let id = instance["id"].as_str().unwrap().to_owned();
        let request = tasks(&app, &bob).await[0].clone();
        let due = crate::due::add_working_days(today, 2);
        assert_eq!(request["dueOn"], day(due));
        // The end: the request's due day, then a day for the approval.
        let (_, detail) = send(&app, Method::GET, &format!("/instances/{id}"), &bob, None).await;
        assert_eq!(
            detail["estimatedEnd"],
            day(crate::due::add_working_days(due, 1))
        );
        assert_eq!(detail["tasks"][0]["dueOn"], day(due));
        notifications(&pool, &directory).await;

        // Not due yet: nobody is reminded. Due today: the role, once.
        assert_eq!(crate::due::remind(&pool, &settings).await.unwrap(), 0);
        sqlx::query("UPDATE tasks SET due_on = $1")
            .bind(today)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(crate::due::remind(&pool, &settings).await.unwrap(), 1);
        assert_eq!(crate::due::remind(&pool, &settings).await.unwrap(), 0);
        let sent = notifications(&pool, &directory).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].title.de.as_str(), sent[0].roles.clone()),
            ("Heute fällig: Antrag stellen", vec!["staff".to_owned()])
        );

        // An approval overdue for days: the supervisor and the deputy.
        complete(&app, &request, &bob, json!({})).await;
        notifications(&pool, &directory).await;
        let before = today.saturating_sub(time::Duration::days(3));
        sqlx::query("UPDATE tasks SET due_on = $1 WHERE completed_at IS NULL")
            .bind(before)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(crate::due::remind(&pool, &settings).await.unwrap(), 1);
        let sent = notifications(&pool, &directory).await;
        assert_eq!(sent[0].users, ["carl", "dora"]);
        let (year, month, date) = (before.year(), u8::from(before.month()), before.day());
        assert_eq!(
            sent[0].title.de,
            format!("Überfällig seit {date:02}.{month:02}.{year}: Antrag freigeben")
        );
        assert_eq!(
            sent[0].title.en,
            format!("Overdue since {year}-{month:02}-{date:02}: Antrag freigeben")
        );
        let (_, detail) = send(&app, Method::GET, &format!("/instances/{id}"), &bob, None).await;
        let kinds: Vec<&str> = detail["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|event| event["kind"].as_str())
            .collect();
        assert_eq!(kinds.iter().filter(|kind| **kind == "reminded").count(), 2);
    }

    #[sqlx::test(migrations = false)]
    async fn the_store_learns_who_takes_part_in_which_process(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, people, .. } = fixture(options).await;
        people
            .lock()
            .unwrap()
            .deputies
            .push(("carl".to_owned(), "dora".to_owned()));
        let bob = caller("bob", &["staff"]);
        send(
            &app,
            Method::POST,
            "/instances",
            &bob,
            Some(json!({ "processId": PROCESS })),
        )
        .await;
        let involved = |user: &str| {
            let app = app.clone();
            let uri = format!("/internal/users/{user}/processes");
            async move { send(&app, Method::GET, &uri, &[], None).await.1 }
        };
        // Started it; the role's open task is not personal.
        assert_eq!(involved("bob").await, json!([PROCESS]));
        assert_eq!(involved("erin").await, json!([]));

        // The approval belongs to the supervisor, and so to their deputy.
        complete(&app, &tasks(&app, &bob).await[0], &bob, json!({})).await;
        assert_eq!(involved("carl").await, json!([PROCESS]));
        assert_eq!(involved("dora").await, json!([PROCESS]));
    }

    /// What the fake webhook target and notify got.
    #[derive(Clone, Default)]
    struct Received(Arc<Mutex<Vec<(String, axum::http::HeaderMap, String)>>>);

    /// A server on localhost: `/hook` answers JSON, `/broken` 503, `/bad`
    /// 400, `/internal/mails` takes mails like notify.
    async fn fake_server() -> (String, Received) {
        use axum::extract::{OriginalUri, State as Shared};
        use axum::http::HeaderMap;
        let received = Received::default();
        let record = |Shared(received): Shared<Received>,
                      OriginalUri(uri): OriginalUri,
                      headers: HeaderMap,
                      body: String| async move {
            let path = uri.path().to_owned();
            received
                .0
                .lock()
                .unwrap()
                .push((path.clone(), headers, body));
            match path.as_str() {
                "/hook" => (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "application/json")],
                    r#"{"status":"gebucht","fremd":1}"#.to_owned(),
                ),
                "/broken" => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    [(header::CONTENT_TYPE, "text/plain")],
                    "wartung".to_owned(),
                ),
                "/bad" => (
                    StatusCode::BAD_REQUEST,
                    [(header::CONTENT_TYPE, "text/plain")],
                    "falsch".to_owned(),
                ),
                _ => (
                    StatusCode::ACCEPTED,
                    [(header::CONTENT_TYPE, "application/json")],
                    "{}".to_owned(),
                ),
            }
        };
        let app = Router::new()
            .fallback(axum::routing::any(record))
            .with_state(received.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{address}"), received)
    }

    /// Request → document → webhook (HMAC, document as body, answer fills a
    /// field) → mail with the document → two failing webhooks → HR checks.
    fn automated(base: &str) -> String {
        format!(
            r#"<?xml version="1.0"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:flowy="urn:flowy:bpmn:1" id="D" targetNamespace="t">
<bpmn:process id="P">
<bpmn:laneSet id="LS">
  <bpmn:lane id="L1" flowy:role="staff"><bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>Request</bpmn:flowNodeRef></bpmn:lane>
  <bpmn:lane id="L2" flowy:role="hr"><bpmn:flowNodeRef>Check</bpmn:flowNodeRef><bpmn:flowNodeRef>E</bpmn:flowNodeRef></bpmn:lane>
</bpmn:laneSet>
<bpmn:startEvent id="S" />
<bpmn:userTask id="Request" name="Antrag"><bpmn:extensionElements><flowy:data field="betrag" /></bpmn:extensionElements></bpmn:userTask>
<bpmn:serviceTask id="Doc" name="Antrag als Datei" flowy:action="document"><bpmn:extensionElements>
  <flowy:document name="antrag-{{{{ersteller.name}}}}.json">{{"betrag": "{{{{betrag}}}}", "von": "{{{{ersteller.name}}}}", "bearbeiter": "{{{{bearbeiter.email}}}}"}}</flowy:document>
</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:serviceTask id="Hook" name="Buchen" flowy:action="webhook"><bpmn:extensionElements>
  <flowy:webhook url="{base}/hook?id={{{{vorgang.id}}}}" method="POST" auth="hmac" credential="hr" document="Doc" />
  <flowy:data field="status" />
</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:sendTask id="Mail" name="Bestätigen"><bpmn:extensionElements>
  <flowy:mail to="{{{{ersteller.email}}}}; chef@example.org" subject="Antrag {{{{flow.name}}}}" attachments="Doc">Status: {{{{status}}}}</flowy:mail>
</bpmn:extensionElements></bpmn:sendTask>
<bpmn:serviceTask id="Broken" name="Melden" flowy:action="webhook"><bpmn:extensionElements>
  <flowy:webhook url="{base}/broken" method="PUT" contentType="text/plain">{{{{betrag}}}}</flowy:webhook>
</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:serviceTask id="Bad" name="Falsch" flowy:action="webhook"><bpmn:extensionElements>
  <flowy:webhook url="{base}/bad" method="GET" />
</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:userTask id="Check" name="Prüfen" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="f1" sourceRef="S" targetRef="Request" />
<bpmn:sequenceFlow id="f2" sourceRef="Request" targetRef="Doc" />
<bpmn:sequenceFlow id="f3" sourceRef="Doc" targetRef="Hook" />
<bpmn:sequenceFlow id="f4" sourceRef="Hook" targetRef="Mail" />
<bpmn:sequenceFlow id="f5" sourceRef="Mail" targetRef="Broken" />
<bpmn:sequenceFlow id="f6" sourceRef="Broken" targetRef="Bad" />
<bpmn:sequenceFlow id="f7" sourceRef="Bad" targetRef="Check" />
<bpmn:sequenceFlow id="f8" sourceRef="Check" targetRef="E" />
</bpmn:process>
</bpmn:definitions>"#
        )
    }

    #[sqlx::test(migrations = false)]
    async fn automatic_tasks_write_documents_call_webhooks_and_send_mails(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture {
            app,
            pool,
            deployments,
            people,
            ..
        } = fixture(options).await;
        let (base, received) = fake_server().await;
        let field = |key: &str| -> DataField {
            serde_json::from_value(
                json!({ "key": key, "label": key.to_uppercase(), "type": "text" }),
            )
            .unwrap()
        };
        let process = Uuid::from_u128(88);
        deployments.lock().unwrap().insert(
            process.to_string(),
            Deployment {
                call_days: HashMap::new(),
                day_minutes: 480,
                documentation_only: false,
                process_id: process,
                name: "Reisekosten".to_owned(),
                owner_role: Some("staff".to_owned()),
                archived: false,
                visibility: crate::services::Visibility::Public,
                version: 1,
                xml: automated(&base),
                data_fields: vec![field("betrag"), field("status")],
            },
        );
        let worker = crate::automation::Worker {
            pool: pool.clone(),
            store: Store::Fixed(deployments.clone()),
            directory: Directory::Fixed(people.clone()),
            notify: Some(crate::notifier::Notify::at(&base)),
            web: crate::web::Web::new(),
            public_url: "https://flowy.test".to_owned(),
        };
        let bob = caller("bob", &["staff"]);
        let hanna = caller("hanna", &["hr"]);
        let (_, instance) = send(
            &app,
            Method::POST,
            "/instances",
            &bob,
            Some(json!({ "processId": process })),
        )
        .await;
        let id = instance["id"].as_str().unwrap().to_owned();
        let request = tasks(&app, &bob).await.remove(0);
        let uri = format!("/tasks/{}/complete", request["id"].as_str().unwrap());
        let (status, _) = send(
            &app,
            Method::POST,
            &uri,
            &bob,
            Some(json!({ "values": { "betrag": "12,50 \"EUR\"" } })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Automatic tasks belong to nobody: neither bob nor HR sees them.
        assert_eq!(tasks(&app, &bob).await, Vec::<Value>::new());
        assert_eq!(tasks(&app, &hanna).await, Vec::<Value>::new());

        worker.run_due().await.unwrap();
        let (_, detail) = send(&app, Method::GET, &format!("/instances/{id}"), &bob, None).await;

        // The document: placeholders filled, JSON escaped, name from the creator.
        let document = &detail["documents"][0];
        assert_eq!(document["name"], "antrag-Bob Bauer.json");
        assert_eq!(document["mediaType"], "application/json");
        let download = format!(
            "/instances/{id}/documents/{}",
            document["id"].as_str().unwrap()
        );
        let (status, file) = send(&app, Method::GET, &download, &bob, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            file,
            json!({ "betrag": "12,50 \"EUR\"", "von": "Bob Bauer", "bearbeiter": "bob@example.org" })
        );
        let (status, _) = send(&app, Method::GET, &download, &caller("eve", &[]), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // The webhook got the document, signed; its answer filled `status`.
        let calls = received.0.lock().unwrap().clone();
        let (path, headers, body) = &calls[0];
        assert_eq!(path, "/hook");
        assert_eq!(headers["content-type"], "application/json");
        assert_eq!(
            headers["x-flowy-signature"],
            crate::web::signature("secret-of-hr", body).as_str()
        );
        let values = &detail["values"];
        assert!(
            values
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value["key"] == "status" && value["value"] == "gebucht"),
            "{values}"
        );

        // The mail went to notify with the document attached.
        let (path, _, mail) = &calls[1];
        assert_eq!(path, "/internal/mails");
        let mail: Value = serde_json::from_str(mail).unwrap();
        assert_eq!(mail["to"], json!(["bob@example.org", "chef@example.org"]));
        assert_eq!(mail["subject"], "Antrag Reisekosten");
        assert_eq!(mail["text"], "Status: gebucht");
        assert_eq!(mail["attachments"][0]["name"], "antrag-Bob Bauer.json");

        // The broken target is tried again later; the task shows the error.
        assert_eq!(calls[2].0, "/broken");
        assert_eq!(calls.len(), 3);
        let open: Vec<&Value> = detail["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|task| task["completedAt"].is_null())
            .collect();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0]["action"], "webhook");
        assert_eq!(open[0]["attempts"], 1);
        assert_eq!(open[0]["lastError"], "Antwort 503: wartung");

        // After the third attempt the flow goes on with a note; a client error at once.
        for _ in 0..2 {
            sqlx::query(
                "UPDATE engine.tasks SET next_attempt_at = now() WHERE completed_at IS NULL",
            )
            .execute(&pool)
            .await
            .unwrap();
            worker.run_due().await.unwrap();
        }
        let paths: Vec<String> = received
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|call| call.0.clone())
            .collect();
        assert_eq!(
            paths,
            [
                "/hook",
                "/internal/mails",
                "/broken",
                "/broken",
                "/broken",
                "/bad"
            ]
        );
        let (_, detail) = send(&app, Method::GET, &format!("/instances/{id}"), &bob, None).await;
        let automations: Vec<&Value> = detail["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|event| event["details"].get("automation"))
            .collect();
        assert_eq!(automations.len(), 5);
        assert_eq!(automations[0]["action"], "document");
        assert_eq!(automations[1]["status"], 200);
        assert_eq!(automations[1]["ignored"], json!(["fremd"]));
        assert_eq!(automations[2]["recipients"], 2);
        assert_eq!(
            (
                automations[3]["ok"].clone(),
                automations[3]["attempts"].clone()
            ),
            (json!(false), json!(3))
        );
        assert_eq!(automations[4]["error"], "Antwort 400: falsch");
        let events = detail["events"].as_array().unwrap();
        assert!(
            events
                .iter()
                .filter(|event| event["kind"] == "task_completed")
                .skip(1)
                .all(|event| event["actor"] == "flowy")
        );
        assert_eq!(tasks(&app, &hanna).await.len(), 1);
    }

    #[sqlx::test(migrations = false)]
    async fn admins_clear_instances_that_ended_long_ago(
        _: PgPoolOptions,
        options: PgConnectOptions,
    ) {
        let Fixture { app, pool, .. } = fixture(options).await;
        let bob = caller("bob", &["staff"]);
        let mut admin = caller("root", &[]);
        admin.push(("x-user-admin".to_owned(), "true".to_owned()));
        let mut ids = Vec::new();
        for _ in 0..3 {
            let start = Some(json!({ "processId": PROCESS }));
            let (_, instance) = send(&app, Method::POST, "/instances", &bob, start).await;
            ids.push(instance["id"].as_str().unwrap().to_owned());
        }
        // Two ended: one four months ago, one today; the third still runs.
        for id in &ids[..2] {
            let cancel = format!("/instances/{id}/cancel");
            let (status, _) = send(&app, Method::POST, &cancel, &bob, Some(json!({}))).await;
            assert_eq!(status, StatusCode::OK);
        }
        sqlx::query(
            "UPDATE engine.instances SET completed_at = now() - interval '4 months' WHERE id = $1",
        )
        .bind(Uuid::parse_str(&ids[0]).unwrap())
        .execute(&pool)
        .await
        .unwrap();

        let ask = |months: i32, dry_run: bool| Some(json!({ "months": months, "dryRun": dry_run }));
        let (status, _) = send(
            &app,
            Method::POST,
            "/trash/old-instances",
            &bob,
            ask(3, true),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(
            &app,
            Method::POST,
            "/trash/old-instances",
            &admin,
            ask(2, true),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let (_, counted) = send(
            &app,
            Method::POST,
            "/trash/old-instances",
            &admin,
            ask(6, true),
        )
        .await;
        assert_eq!(counted["count"], 0);
        let (_, counted) = send(
            &app,
            Method::POST,
            "/trash/old-instances",
            &admin,
            ask(3, true),
        )
        .await;
        assert_eq!(counted["count"], 1);
        let (_, cleared) = send(
            &app,
            Method::POST,
            "/trash/old-instances",
            &admin,
            ask(3, false),
        )
        .await;
        assert_eq!(cleared["count"], 1);
        let (_, trash) = send(&app, Method::GET, "/trash/instances", &admin, None).await;
        assert_eq!(trash.as_array().unwrap().len(), 1);
        assert_eq!(trash[0]["id"], ids[0].as_str());
        let (_, counted) = send(
            &app,
            Method::POST,
            "/trash/old-instances",
            &admin,
            ask(1, true),
        )
        .await;
        assert_eq!(counted["count"], 0);
    }

    /// Parent: request (enters betrag) → document → call of the child (hands
    /// the document over, takes back status) → end. Child: fill (shows betrag,
    /// enters status, writes a note) → end. Everything in the lane of staff.
    /// The parent names the child by its key `laptop` (issue #98).
    fn calling_flows() -> (String, String) {
        let header = r#"<?xml version="1.0"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:flowy="urn:flowy:bpmn:1" id="D" targetNamespace="t">"#;
        let parent = format!(
            r#"{header}
<bpmn:process id="P">
<bpmn:laneSet id="LS"><bpmn:lane id="L" flowy:role="staff">
  <bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>Request</bpmn:flowNodeRef><bpmn:flowNodeRef>Call</bpmn:flowNodeRef>
</bpmn:lane></bpmn:laneSet>
<bpmn:startEvent id="S" />
<bpmn:userTask id="Request" name="Antrag"><bpmn:extensionElements><flowy:data field="betrag" /><flowy:data field="beginn" /></bpmn:extensionElements></bpmn:userTask>
<bpmn:serviceTask id="Doc" name="Datei" flowy:action="document"><bpmn:extensionElements>
  <flowy:document name="antrag.txt">Betrag {{{{betrag}}}}</flowy:document>
</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:callActivity id="Call" name="Laptop bestellen" calledElement="laptop" flowy:documents="Doc">
  <bpmn:extensionElements>
    <flowy:data field="status" /><flowy:data field="seriennummer" />
    <flowy:send from="beginn" to="bis" offset="-7" /><flowy:receive from="geraet" to="seriennummer" />
  </bpmn:extensionElements>
</bpmn:callActivity>
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="f1" sourceRef="S" targetRef="Request" />
<bpmn:sequenceFlow id="f2" sourceRef="Request" targetRef="Doc" />
<bpmn:sequenceFlow id="f3" sourceRef="Doc" targetRef="Call" />
<bpmn:sequenceFlow id="f4" sourceRef="Call" targetRef="E" />
</bpmn:process></bpmn:definitions>"#
        );
        let child = format!(
            r#"{header}
<bpmn:process id="C">
<bpmn:laneSet id="LS"><bpmn:lane id="L" flowy:role="staff">
  <bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>Fill</bpmn:flowNodeRef>
</bpmn:lane></bpmn:laneSet>
<bpmn:startEvent id="S" />
<bpmn:userTask id="Fill" name="Bestellen"><bpmn:extensionElements>
  <flowy:data field="betrag" use="show" /><flowy:data field="bis" use="show" />
  <flowy:data field="status" /><flowy:data field="geraet" />
</bpmn:extensionElements></bpmn:userTask>
<bpmn:serviceTask id="Note" name="Notiz" flowy:action="document"><bpmn:extensionElements>
  <flowy:document name="bestellung.md">Status {{{{status}}}}</flowy:document>
</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="f1" sourceRef="S" targetRef="Fill" />
<bpmn:sequenceFlow id="f2" sourceRef="Fill" targetRef="Note" />
<bpmn:sequenceFlow id="f3" sourceRef="Note" targetRef="E" />
</bpmn:process></bpmn:definitions>"#
        );
        (parent, child)
    }

    #[sqlx::test(migrations = false)]
    async fn call_tasks_start_flows_and_wait_for_them(_: PgPoolOptions, options: PgConnectOptions) {
        let Fixture {
            app,
            pool,
            deployments,
            people,
            ..
        } = fixture(options).await;
        let typed = |key: &str, field_type: &str| -> DataField {
            serde_json::from_value(
                json!({ "key": key, "label": key.to_uppercase(), "type": field_type }),
            )
            .unwrap()
        };
        let field = |key: &str| typed(key, "text");
        let (parent_id, child_id) = (Uuid::from_u128(61), Uuid::from_u128(62));
        let (parent_xml, child_xml) = calling_flows();
        for (id, name, xml, fields) in [
            (
                parent_id,
                "Neue Mitarbeiterin",
                parent_xml,
                vec![
                    field("betrag"),
                    field("status"),
                    typed("beginn", "date"),
                    field("seriennummer"),
                ],
            ),
            (
                child_id,
                "Laptop",
                child_xml,
                vec![
                    field("betrag"),
                    field("status"),
                    typed("bis", "date"),
                    field("geraet"),
                ],
            ),
        ] {
            // The Store finds a flow by id and, as call tasks name it, by key (issue #98).
            let deployment = Deployment {
                call_days: HashMap::new(),
                day_minutes: 480,
                documentation_only: false,
                process_id: id,
                name: name.to_owned(),
                owner_role: Some("staff".to_owned()),
                archived: false,
                visibility: crate::services::Visibility::Public,
                version: 1,
                xml,
                data_fields: fields,
            };
            if id == child_id {
                deployments
                    .lock()
                    .unwrap()
                    .insert("laptop".to_owned(), deployment.clone());
            }
            deployments
                .lock()
                .unwrap()
                .insert(id.to_string(), deployment);
        }
        let worker = crate::automation::Worker {
            pool: pool.clone(),
            store: Store::Fixed(deployments.clone()),
            directory: Directory::Fixed(people.clone()),
            notify: None,
            web: crate::web::Web::new(),
            public_url: String::new(),
        };
        let bob = caller("bob", &["staff"]);
        let eve = caller("eve", &[]);
        let start = Some(json!({ "processId": parent_id }));
        let (_, parent) = send(&app, Method::POST, "/instances", &bob, start).await;
        let parent = parent["id"].as_str().unwrap().to_owned();
        let request = tasks(&app, &bob).await.remove(0);
        let uri = format!("/tasks/{}/complete", request["id"].as_str().unwrap());
        let values = Some(json!({ "values": { "betrag": "1200", "beginn": "2027-03-01" } }));
        let (status, body) = send(&app, Method::POST, &uri, &bob, values).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        worker.run_due().await.unwrap();

        // The call task is a task of the lane, with the flow it starts instead of a form.
        let call = tasks(&app, &bob).await.remove(0);
        assert_eq!(call["name"], "Laptop bestellen");
        assert_eq!(
            call["call"],
            json!({ "processId": child_id, "processName": "Laptop" })
        );
        let call_id = call["id"].as_str().unwrap().to_owned();
        let complete = format!("/tasks/{call_id}/complete");
        let (status, error) = send(&app, Method::POST, &complete, &bob, Some(json!({}))).await;
        assert_eq!(
            (status, error["error"].clone()),
            (StatusCode::CONFLICT, json!("not_completable"))
        );
        let start_call = format!("/tasks/{call_id}/start");
        let (status, _) = send(&app, Method::POST, &start_call, &eve, Some(json!({}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // A secret flow cannot be called (issue #73), and its name stays hidden.
        let secret = |visibility| {
            for deployment in deployments.lock().unwrap().values_mut() {
                if deployment.process_id == child_id {
                    deployment.visibility = visibility;
                }
            }
        };
        secret(crate::services::Visibility::Secret);
        let (status, error) = send(&app, Method::POST, &start_call, &bob, Some(json!({}))).await;
        assert_eq!(
            (status, error["error"].clone()),
            (StatusCode::CONFLICT, json!("called_flow_secret"))
        );
        secret(crate::services::Visibility::Locked);

        // Starting it: bob is the creator; betrag and the document go along.
        let (status, child) = send(&app, Method::POST, &start_call, &bob, Some(json!({}))).await;
        assert_eq!(status, StatusCode::CREATED, "{child}");
        let child_instance = child["id"].as_str().unwrap().to_owned();
        assert_eq!(child["startedBy"]["id"], "bob");
        assert_eq!(child["parent"]["id"], parent.as_str());
        let (status, _) = send(&app, Method::POST, &start_call, &bob, Some(json!({}))).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (_, detail) = send(
            &app,
            Method::GET,
            &format!("/instances/{child_instance}"),
            &bob,
            None,
        )
        .await;
        assert_eq!(
            detail["parent"]["processName"], "Neue Mitarbeiterin",
            "{detail}"
        );
        let has = |instance: &Value, key: &str, expected: &str| {
            instance["values"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value["key"] == key && value["value"] == expected)
        };
        assert!(has(&detail, "betrag", "1200"));
        // Mapped with its offset (issue #72): a week before the start.
        assert!(has(&detail, "bis", "2027-02-22"), "{detail}");
        assert_eq!(detail["documents"][0]["name"], "antrag.txt");
        assert_eq!(detail["documents"][0]["fromInstanceId"], parent.as_str());
        // The waiting call task left the list; the new instance's task is there.
        let open = tasks(&app, &bob).await;
        assert_eq!(open.len(), 1);
        assert_eq!(open[0]["name"], "Bestellen");
        let (_, waiting) = send(
            &app,
            Method::GET,
            &format!("/instances/{parent}"),
            &bob,
            None,
        )
        .await;
        let call_summary = waiting["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["name"] == "Laptop bestellen")
            .unwrap()
            .clone();
        assert_eq!(call_summary["childId"], child_instance.as_str());

        // Withdrawn: the call task can be started again.
        let withdraw = format!("/instances/{child_instance}/cancel");
        assert_eq!(
            send(&app, Method::POST, &withdraw, &bob, Some(json!({})))
                .await
                .0,
            StatusCode::OK
        );
        worker.run_due().await.unwrap();
        let open = tasks(&app, &bob).await;
        assert_eq!(open.len(), 1);
        assert_eq!(open[0]["id"], call_id.as_str());

        // Started again and done: status and the new document come back, the parent ends.
        let (_, child) = send(&app, Method::POST, &start_call, &bob, Some(json!({}))).await;
        let child_instance = child["id"].as_str().unwrap().to_owned();
        let fill = tasks(&app, &bob).await.remove(0);
        let uri = format!("/tasks/{}/complete", fill["id"].as_str().unwrap());
        let values = Some(json!({ "values": { "status": "bestellt", "geraet": "SN-42" } }));
        assert_eq!(
            send(&app, Method::POST, &uri, &bob, values).await.0,
            StatusCode::OK
        );
        worker.run_due().await.unwrap();
        worker.run_due().await.unwrap();
        let (_, done) = send(
            &app,
            Method::GET,
            &format!("/instances/{parent}"),
            &bob,
            None,
        )
        .await;
        assert_eq!(done["status"], "completed", "{done}");
        assert!(has(&done, "status", "bestellt"));
        assert!(has(&done, "seriennummer", "SN-42"), "{done}");
        let names: Vec<&str> = done["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|document| document["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["antrag.txt", "bestellung.md"]);
        let kinds: Vec<&str> = done["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["kind"].as_str().unwrap())
            .collect();
        assert!(
            kinds.contains(&"call_started") && kinds.contains(&"call_ended"),
            "{kinds:?}"
        );
        let last = done["events"]
            .as_array()
            .unwrap()
            .iter()
            .rfind(|event| event["kind"] == "task_completed")
            .unwrap();
        assert_eq!(
            last["details"]["automation"]["child"],
            child_instance.as_str()
        );

        // Cancelling the parent cancels what it started.
        let start = Some(json!({ "processId": parent_id }));
        let (_, parent) = send(&app, Method::POST, "/instances", &bob, start).await;
        let parent = parent["id"].as_str().unwrap().to_owned();
        let request = tasks(&app, &bob).await.remove(0);
        let uri = format!("/tasks/{}/complete", request["id"].as_str().unwrap());
        send(
            &app,
            Method::POST,
            &uri,
            &bob,
            Some(json!({ "values": { "betrag": "5" } })),
        )
        .await;
        worker.run_due().await.unwrap();
        let call = tasks(&app, &bob).await.remove(0);
        let (_, child) = send(
            &app,
            Method::POST,
            &format!("/tasks/{}/start", call["id"].as_str().unwrap()),
            &bob,
            Some(json!({})),
        )
        .await;
        let child_instance = child["id"].as_str().unwrap().to_owned();
        let cancel = format!("/instances/{parent}/cancel");
        assert_eq!(
            send(&app, Method::POST, &cancel, &bob, Some(json!({})))
                .await
                .0,
            StatusCode::OK
        );
        let (_, child) = send(
            &app,
            Method::GET,
            &format!("/instances/{child_instance}"),
            &bob,
            None,
        )
        .await;
        assert_eq!(child["status"], "cancelled");
        assert_eq!(tasks(&app, &bob).await, Vec::<Value>::new());
    }
}
