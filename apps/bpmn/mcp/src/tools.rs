//! The MCP tools (ADR 24): reading, working, modelling and the catalogs.
//!
//! Every tool calls the Store or the engine with the caller's identity; a
//! refusal there (rights, scopes, checks) comes back as a tool error the
//! agent can read, never as a protocol error.

use axum::http::request::Parts;
use axum::http::{HeaderMap, Method};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData as McpError, ServerHandler, schemars, tool, tool_handler, tool_router};
use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::backend::{Backend, Body, Failure, Service};

/// What agents read first about this server.
const INSTRUCTIONS: &str = "flowy runs manual workflows modelled in BPMN. A flow belongs to a role; \
its lanes say who does which task. Instances are running flows; tasks are what people do in them. \
Find flows with list_flows and read one with get_flow (its BPMN describes every task in words). \
Start one with start_instance, see your work with my_tasks and finish a task with complete_task: \
values go by data field key, and after a task that leads to an exclusive gateway, `choices` maps \
the gateway id to the id of the sequence flow to take. To model, create_flow, then save_draft with \
BPMN 2.0, check_bpmn and deploy_flow. Everything runs with the rights of the API key's owner and \
only within the key's scopes (read, work, model, admin).";

#[derive(Clone)]
pub struct Flowy {
    backend: Backend,
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListFlows {
    /// Only flows whose name, or the name of one of their tasks' elements, contains this text.
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct FlowRef {
    /// The flow's id, its key or its exact name.
    pub flow: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetFlow {
    /// The flow's id, its key or its exact name.
    pub flow: String,
    /// Also return the draft being edited (only for those who may change the flow).
    #[serde(default)]
    pub draft: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListInstances {
    /// `mine` (started by me, the default), `involved` (I took part) or `visible` (all I may see).
    #[serde(default)]
    pub scope: Option<String>,
    /// `running`, `completed` or `all` (the default).
    #[serde(default)]
    pub status: Option<String>,
    /// Only instances of this flow (id, key or exact name).
    #[serde(default)]
    pub flow: Option<String>,
    /// Only instances whose name contains this text.
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InstanceRef {
    pub instance_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Catalog {
    DataFields,
    Elements,
    Tags,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListCatalog {
    pub catalog: Catalog,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct StartInstance {
    /// The flow's id, its key or its exact name; its newest version starts.
    pub flow: String,
    /// A name for the instance; by default "<flow> - <creator> <date>".
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CompleteTask {
    pub task_id: String,
    /// Values for the data fields the task enters, by key; `null` clears a value.
    #[serde(default)]
    pub values: Option<Map<String, Value>>,
    /// For exclusive gateways after the task: gateway id → id of the sequence flow to take.
    #[serde(default)]
    pub choices: Option<Map<String, Value>>,
    /// Shown in the instance's history.
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct StartCall {
    /// A call task assigned to me that has not started its flow yet.
    pub task_id: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct WithdrawInstance {
    pub instance_id: String,
    /// Why; shown in the instance's history.
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateFlow {
    pub name: String,
    /// Key of the role the flow belongs to; its members may change it.
    pub owner_role: String,
    /// A few sentences about the flow.
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SaveDraft {
    /// The flow's id, its key or its exact name.
    pub flow: String,
    /// The whole BPMN 2.0 document.
    pub bpmn: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CheckBpmn {
    /// The whole BPMN 2.0 document.
    pub bpmn: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateDataField {
    /// Lowercase letters, digits and hyphens, starting with a letter; never changes.
    pub key: String,
    pub label: String,
    /// `text`, `long-text`, `number`, `amount`, `date`, `choice` or `yes-no`; never changes.
    #[serde(rename = "type")]
    pub field_type: String,
    /// The options of a `choice` field.
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateElement {
    /// Lowercase letters, digits and hyphens; tasks refer to it in `flowy:element`.
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateTag {
    /// Lowercase letters, digits and hyphens.
    pub key: String,
    pub name: String,
}

type Outcome = Result<CallToolResult, McpError>;

#[tool_router]
impl Flowy {
    pub fn new(backend: Backend) -> Self {
        Self {
            backend,
            tool_router: Self::tool_router(),
        }
    }

    // --- read ---------------------------------------------------------------

    #[tool(
        description = "Find flows I may see, with id, key, owner role, newest version and tags.",
        annotations(read_only_hint = true)
    )]
    async fn list_flows(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<ListFlows>,
    ) -> Outcome {
        let path = match args
            .text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            Some(text) => format!("/processes?q={}", encode(text)),
            None => "/processes".to_owned(),
        };
        answer(self.get(&http.headers, Service::Store, &path).await)
    }

    #[tool(
        description = "Read a flow and the BPMN of its newest version; every task carries a description in words.",
        annotations(read_only_hint = true)
    )]
    async fn get_flow(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<GetFlow>,
    ) -> Outcome {
        answer(
            self.flow_with_bpmn(&http.headers, &args.flow, args.draft)
                .await,
        )
    }

    #[tool(
        description = "List instances, newest first.",
        annotations(read_only_hint = true)
    )]
    async fn list_instances(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<ListInstances>,
    ) -> Outcome {
        let result = async {
            let mut query = vec![];
            if let Some(scope) = &args.scope {
                query.push(format!("scope={}", encode(scope)));
            }
            if let Some(status) = &args.status {
                query.push(format!("status={}", encode(status)));
            }
            if let Some(text) = &args.text {
                query.push(format!("q={}", encode(text)));
            }
            if let Some(flow) = &args.flow {
                query.push(format!(
                    "processId={}",
                    self.flow_id(&http.headers, flow).await?
                ));
            }
            self.get(
                &http.headers,
                Service::Engine,
                &format!("/instances?{}", query.join("&")),
            )
            .await
        }
        .await;
        answer(result)
    }

    #[tool(
        description = "An instance with its state, data, open tasks and history.",
        annotations(read_only_hint = true)
    )]
    async fn get_instance(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<InstanceRef>,
    ) -> Outcome {
        let path = format!("/instances/{}", id(&args.instance_id));
        answer(self.get(&http.headers, Service::Engine, &path).await)
    }

    #[tool(
        description = "My open tasks: those of my roles, those assigned to me and approvals for people I lead or stand in for.",
        annotations(read_only_hint = true)
    )]
    async fn my_tasks(&self, Extension(http): Extension<Parts>) -> Outcome {
        answer(self.get(&http.headers, Service::Engine, "/tasks").await)
    }

    #[tool(
        description = "List a catalog: data_fields (what tasks enter and show), elements (what tasks are) or tags.",
        annotations(read_only_hint = true)
    )]
    async fn list_catalog(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<ListCatalog>,
    ) -> Outcome {
        let path = match args.catalog {
            Catalog::DataFields => "/data-fields",
            Catalog::Elements => "/elements",
            Catalog::Tags => "/tags",
        };
        answer(self.get(&http.headers, Service::Store, path).await)
    }

    #[tool(
        description = "Check a BPMN 2.0 document as flowy would on deploy, without saving it.",
        annotations(read_only_hint = true)
    )]
    async fn check_bpmn(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<CheckBpmn>,
    ) -> Outcome {
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Store,
                    Method::POST,
                    "/validate",
                    Body::Xml(args.bpmn),
                )
                .await,
        )
    }

    // --- work (scope work) --------------------------------------------------

    #[tool(
        description = "Start the newest version of a flow. Answers with the instance and my open tasks in it, \
                       usually the first one to complete.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn start_instance(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<StartInstance>,
    ) -> Outcome {
        let result = async {
            let process_id = self.flow_id(&http.headers, &args.flow).await?;
            let mut body = json!({ "processId": process_id });
            if let Some(name) = args.name {
                body["name"] = Value::String(name);
            }
            let instance = self
                .backend
                .call(
                    &http.headers,
                    Service::Engine,
                    Method::POST,
                    "/instances",
                    Body::Json(body),
                )
                .await?;
            let tasks = self.get(&http.headers, Service::Engine, "/tasks").await?;
            let mine: Vec<&Value> = tasks
                .as_array()
                .into_iter()
                .flatten()
                .filter(|task| task["instanceId"] == instance["id"])
                .collect();
            Ok(json!({ "instance": instance, "myOpenTasks": mine }))
        }
        .await;
        answer(result)
    }

    #[tool(
        description = "Complete a task with values, choices and a comment.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn complete_task(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<CompleteTask>,
    ) -> Outcome {
        let mut body = json!({
            "values": args.values.unwrap_or_default(),
            "choices": args.choices.unwrap_or_default(),
        });
        if let Some(comment) = args.comment {
            body["comment"] = Value::String(comment);
        }
        let path = format!("/tasks/{}/complete", id(&args.task_id));
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Engine,
                    Method::POST,
                    &path,
                    Body::Json(body),
                )
                .await,
        )
    }

    #[tool(
        description = "Start the flow a call task names; the task waits until that instance ends.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn start_call_task(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<StartCall>,
    ) -> Outcome {
        let body = args
            .name
            .map_or_else(|| json!({}), |name| json!({ "name": name }));
        let path = format!("/tasks/{}/start", id(&args.task_id));
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Engine,
                    Method::POST,
                    &path,
                    Body::Json(body),
                )
                .await,
        )
    }

    #[tool(
        description = "Withdraw an instance I started, or cancel one as owner role or admin. It ends for good.",
        annotations(read_only_hint = false, destructive_hint = true)
    )]
    async fn withdraw_instance(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<WithdrawInstance>,
    ) -> Outcome {
        let body = args
            .comment
            .map_or_else(|| json!({}), |comment| json!({ "comment": comment }));
        let path = format!("/instances/{}/cancel", id(&args.instance_id));
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Engine,
                    Method::POST,
                    &path,
                    Body::Json(body),
                )
                .await,
        )
    }

    // --- model (scope model) ------------------------------------------------

    #[tool(
        description = "Create an empty flow owned by a role; then save_draft and deploy_flow.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_flow(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<CreateFlow>,
    ) -> Outcome {
        let body = json!({
            "name": args.name,
            "ownerRole": args.owner_role,
            "description": args.description.unwrap_or_default(),
        });
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Store,
                    Method::POST,
                    "/processes",
                    Body::Json(body),
                )
                .await,
        )
    }

    #[tool(
        description = "Save a BPMN 2.0 document as the flow's draft. flowy sets the process id and name itself.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn save_draft(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<SaveDraft>,
    ) -> Outcome {
        let result = async {
            let process_id = self.flow_id(&http.headers, &args.flow).await?;
            let path = format!("/processes/{process_id}/draft");
            self.backend
                .call(
                    &http.headers,
                    Service::Store,
                    Method::PUT,
                    &path,
                    Body::Xml(args.bpmn),
                )
                .await?;
            Ok(json!({ "saved": true, "flowId": process_id }))
        }
        .await;
        answer(result)
    }

    #[tool(
        description = "Deploy the flow's draft as its newest version; new instances start from it. Its diagram image (for exports, ADR 25) comes when the editor deploys or an admin draws missing diagrams there.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn deploy_flow(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<FlowRef>,
    ) -> Outcome {
        let result = async {
            let process_id = self.flow_id(&http.headers, &args.flow).await?;
            let path = format!("/processes/{process_id}/versions");
            self.backend
                .call(
                    &http.headers,
                    Service::Store,
                    Method::POST,
                    &path,
                    Body::None,
                )
                .await
        }
        .await;
        answer(result)
    }

    // --- catalogs (scope model) ---------------------------------------------

    #[tool(
        description = "Add a data field to the catalog, for tasks to enter and show.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_data_field(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<CreateDataField>,
    ) -> Outcome {
        let body = json!({
            "key": args.key,
            "label": args.label,
            "type": args.field_type,
            "options": args.options,
        });
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Store,
                    Method::POST,
                    "/data-fields",
                    Body::Json(body),
                )
                .await,
        )
    }

    #[tool(
        description = "Add an element to the catalog: a kind of task that flows refer to by key.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_element(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<CreateElement>,
    ) -> Outcome {
        let body = json!({ "key": args.key, "name": args.name, "description": args.description });
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Store,
                    Method::POST,
                    "/elements",
                    Body::Json(body),
                )
                .await,
        )
    }

    #[tool(
        description = "Add a tag to the catalog, for sorting flows.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn create_tag(
        &self,
        Extension(http): Extension<Parts>,
        Parameters(args): Parameters<CreateTag>,
    ) -> Outcome {
        let body = json!({ "key": args.key, "name": args.name });
        answer(
            self.backend
                .call(
                    &http.headers,
                    Service::Store,
                    Method::POST,
                    "/tags",
                    Body::Json(body),
                )
                .await,
        )
    }
}

// The macro writes async functions without `.await`; newer clippy names that
// lint, older ones do not know it yet.
#[tool_handler(router = self.tool_router)]
#[allow(unknown_lints, clippy::unused_async_trait_impl)]
impl ServerHandler for Flowy {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(INSTRUCTIONS)
    }
}

impl Flowy {
    async fn get(
        &self,
        caller: &HeaderMap,
        service: Service,
        path: &str,
    ) -> Result<Value, Failure> {
        self.backend
            .call(caller, service, Method::GET, path, Body::None)
            .await
    }

    /// The id of a flow given by id, key or exact name.
    async fn flow_id(&self, caller: &HeaderMap, flow: &str) -> Result<Uuid, Failure> {
        let flow = flow.trim();
        if let Ok(id) = Uuid::parse_str(flow) {
            return Ok(id);
        }
        let flows = self
            .get(caller, Service::Store, "/processes?callable=true")
            .await?;
        let found: Vec<&Value> = flows
            .as_array()
            .into_iter()
            .flatten()
            .filter(|candidate| {
                candidate["key"] == flow
                    || candidate["name"]
                        .as_str()
                        .is_some_and(|name| name.eq_ignore_ascii_case(flow))
            })
            .collect();
        match found.as_slice() {
            [one] => one["id"]
                .as_str()
                .and_then(|id| Uuid::parse_str(id).ok())
                .ok_or_else(|| Failure("The flow has no id.".to_owned())),
            [] => Err(Failure(format!(
                "There is no flow {flow:?} that you may see; list_flows shows the ones there are."
            ))),
            _ => Err(Failure(format!(
                "Several flows are called {flow:?}; give its id or key instead."
            ))),
        }
    }

    async fn flow_with_bpmn(
        &self,
        caller: &HeaderMap,
        flow: &str,
        draft: bool,
    ) -> Result<Value, Failure> {
        let id = self.flow_id(caller, flow).await?;
        let process = self
            .get(caller, Service::Store, &format!("/processes/{id}"))
            .await?;
        let mut answer = json!({ "flow": process });
        if let Some(number) = process["latestVersion"].as_i64() {
            let version = self
                .get(
                    caller,
                    Service::Store,
                    &format!("/processes/{id}/versions/{number}"),
                )
                .await?;
            answer["newestVersion"] = json!({ "number": number, "bpmn": version["xml"] });
        }
        if draft {
            answer["draft"] = self
                .get(caller, Service::Store, &format!("/processes/{id}/draft"))
                .await?;
        }
        Ok(answer)
    }
}

/// The answer of a tool: the JSON, or the refusal as a tool error.
fn answer(result: Result<Value, Failure>) -> Outcome {
    match result {
        Ok(Value::Null) => Ok(CallToolResult::success(vec![ContentBlock::text("Done.")])),
        Ok(value) => Ok(CallToolResult::success(vec![ContentBlock::json(value)?])),
        Err(Failure(message)) => Ok(CallToolResult::error(vec![ContentBlock::text(message)])),
    }
}

/// An id for a path: only the characters ids have, so nothing can reach another route.
fn id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
        .collect()
}

/// Percent-encodes a query value.
fn encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_cannot_leave_their_path() {
        assert_eq!(id(" 1b4e…/../../internal "), "1b4einternal");
        assert_eq!(id("0b8f-11"), "0b8f-11");
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(encode("Urlaub & Reise"), "Urlaub%20%26%20Reise");
        assert_eq!(encode("Übung"), "%C3%9Cbung");
    }
}
