//! BPMN model of flowy.
//!
//! [`parse`] reads a BPMN 2.0 XML document and checks that it only uses the
//! subset the engine can run (ADR 3): one process with start and end events,
//! tasks done by people (user, manual or plain tasks), exclusive and parallel
//! gateways, sequence flows and lanes.
//! The result is either a [`ProcessModel`] the engine can work with or the full
//! list of [`Problem`]s, so a modeller can fix everything in one go.
//!
//! [`fields`] holds the data fields of the catalog and the checks of the values
//! entered for them (ADR 15, ADR 16). Tasks use data fields with `flowy:data`,
//! and the process names the fields that cannot change once entered with
//! `flowy:fixed`.
//!
//! This crate has no I/O and is shared by the Store (validation on deploy) and
//! the Engine (running instances).

pub mod automation;
pub mod call;
mod check;
pub mod durations;
pub mod fields;
pub mod process_key;
mod read;
mod references;
pub mod standard;
pub mod templates;

pub use automation::Automation;
pub use call::Call;
pub use references::{References, references};

use serde::Serialize;

/// Namespace of BPMN 2.0 model elements.
pub const BPMN_MODEL_NS: &str = "http://www.omg.org/spec/BPMN/20100524/MODEL";
/// Namespace of BPMN 2.0 diagram interchange (shapes and edges).
pub const BPMN_DI_NS: &str = "http://www.omg.org/spec/BPMN/20100524/DI";
/// Namespace of flowy's own BPMN attributes, such as `flowy:role` on lanes.
pub const FLOWY_NS: &str = "urn:flowy:bpmn:1";

/// Who completes the tasks of a lane when it is not a role (ADR 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Performer {
    /// The supervisor of the person who started the instance, or one of their
    /// deputies; never the instance creator themselves.
    CreatorSupervisor,
}

impl Performer {
    /// Value of the attribute `flowy:performer`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::CreatorSupervisor => "creator-supervisor",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        (key == Self::CreatorSupervisor.key()).then_some(Self::CreatorSupervisor)
    }
}

/// Kind of a flow node the engine can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeKind {
    StartEvent,
    EndEvent,
    /// A step done by a person: `userTask`, `manualTask` or a plain `task`.
    UserTask,
    /// The user picks exactly one outgoing path.
    ExclusiveGateway,
    /// Splits into all outgoing paths or waits for all incoming ones.
    ParallelGateway,
    /// Run by the engine: a webhook, a mail or a document (ADR 18).
    Automatic,
    /// A person of the lane starts another flow; this one waits for it (ADR 19).
    Call,
}

/// A flow node of the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: String,
    pub name: Option<String>,
    pub kind: NodeKind,
    /// Key of the role of the node's lane; for tasks the role that may complete them (ADR 8).
    pub role: Option<String>,
    /// Set instead of `role` when a person completes the node's tasks (ADR 10).
    pub performer: Option<Performer>,
    /// Key of the catalog element a task stands for, from `flowy:element` (issue #18).
    pub element: Option<String>,
    /// Data fields the task enters or shows, from `flowy:data` (ADR 16).
    pub data: Vec<DataRef>,
    /// What an automatic task does (ADR 18).
    pub automation: Option<Automation>,
    /// What a call task starts (ADR 19).
    pub call: Option<Call>,
    /// Working days (Monday to Friday) a person has for the task, from
    /// `flowy:duration` (ADR 22, issue #82); call tasks take as long as the
    /// flow they start.
    pub duration: Option<u32>,
}

/// Longest duration a task may get: about a year of working days.
pub const MAX_DURATION_DAYS: u32 = 260;

/// How a task uses a data field (ADR 16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DataUse {
    /// The task asks for the value.
    Enter,
    /// The task shows the value, e.g. to decide on it.
    Show,
}

/// A data field a task uses: `<flowy:data field="…" use="enter|show" required="true"/>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataRef {
    /// Key of the data field in the catalog.
    pub field: String,
    #[serde(rename = "use")]
    pub data_use: DataUse,
    /// Only for `enter`: the task cannot be completed without a value.
    pub required: bool,
}

/// A lane: a part of the process that belongs to one role or one performer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lane {
    pub id: String,
    /// Name shown in the diagram.
    pub name: Option<String>,
    /// Key of the flowy role, from the attribute `flowy:role`.
    pub role: Option<String>,
    /// From the attribute `flowy:performer`, instead of a role (ADR 10).
    pub performer: Option<Performer>,
}

/// A sequence flow between two nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceFlow {
    pub id: String,
    /// Label shown to the user when choosing a path at an exclusive gateway.
    pub name: Option<String>,
    pub source: String,
    pub target: String,
}

/// A validated process that only uses the supported BPMN subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessModel {
    pub id: String,
    pub name: Option<String>,
    pub nodes: Vec<Node>,
    pub flows: Vec<SequenceFlow>,
    pub lanes: Vec<Lane>,
    /// Data fields that cannot change once they have a value, from `flowy:fixed` on the process (ADR 16).
    pub fixed: Vec<String>,
}

impl ProcessModel {
    /// Keys of every data field the process uses, in order of first use, without duplicates.
    #[must_use]
    pub fn data_fields(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = Vec::new();
        for data in self.nodes.iter().flat_map(|node| &node.data) {
            if !keys.contains(&data.field.as_str()) {
                keys.push(&data.field);
            }
        }
        keys
    }
}

impl ProcessModel {
    /// Returns the node with the given id.
    #[must_use]
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Returns the flows leaving the given node.
    pub fn outgoing<'a>(&'a self, node_id: &'a str) -> impl Iterator<Item = &'a SequenceFlow> {
        self.flows.iter().filter(move |flow| flow.source == node_id)
    }

    /// Returns the flows entering the given node.
    pub fn incoming<'a>(&'a self, node_id: &'a str) -> impl Iterator<Item = &'a SequenceFlow> {
        self.flows.iter().filter(move |flow| flow.target == node_id)
    }

    /// The role whose members may start the process: of the start event's lane,
    /// `everyone` when it has none (ADR 9).
    #[must_use]
    pub fn start_role(&self) -> &str {
        self.start_event()
            .role
            .as_deref()
            .unwrap_or(references::EVERYONE)
    }

    /// Returns the single start event. Validation guarantees there is exactly one.
    ///
    /// # Panics
    ///
    /// Panics if the model has no start event, which [`parse`] never returns.
    #[must_use]
    pub fn start_event(&self) -> &Node {
        self.nodes
            .iter()
            .find(|node| node.kind == NodeKind::StartEvent)
            .expect("a validated model has exactly one start event")
    }
}

/// Machine-readable kind of a [`Problem`], so clients can show their own texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemCode {
    InvalidXml,
    NotBpmn,
    ProcessCount,
    UnsupportedElement,
    UnsupportedEventDefinition,
    ConditionNotSupported,
    MissingId,
    DuplicateId,
    StartEventCount,
    EndEventMissing,
    UnknownFlowReference,
    InvalidFlowCount,
    UnnamedChoice,
    /// A lane with tasks has neither `flowy:role` nor `flowy:performer`.
    LaneWithoutRole,
    /// A lane has both `flowy:role` and `flowy:performer`.
    LaneRoleAndPerformer,
    /// `flowy:performer` has a value flowy does not know.
    UnknownPerformer,
    /// The start event lies in a lane without a role; the role decides who may start (ADR 9).
    StartLaneWithoutRole,
    /// A lane refers to a role that does not exist (checked by the Store, which knows the roles).
    UnknownRole,
    /// A task refers to a catalog element that does not exist (checked by the Store).
    UnknownElement,
    /// A task refers to a data field that does not exist (checked by the Store, ADR 16).
    UnknownDataField,
    /// `flowy:data` without a field, with an unknown `use`, or a field twice in one task.
    InvalidDataUse,
    /// An automatic task misses a setting or refers to something that is not there (ADR 18).
    InvalidAutomation,
    /// A template uses a placeholder that is neither a data field of the process nor a known value.
    UnknownPlaceholder,
    /// An exclusive gateway with a choice follows an automatic task directly.
    ChoiceAfterAutomation,
    /// A webhook refers to a credential that does not exist (checked by the Store).
    UnknownCredential,
    /// A call task misses its flow or names something that is no document task (ADR 19).
    InvalidCall,
    /// An exclusive gateway with a choice follows a call task directly.
    ChoiceAfterCall,
    /// A call task hands a data field over that does not fit: another type,
    /// an offset the type has none of, or a field the other flow does not use
    /// (issue #72; types and the other flow are checked by the Store).
    InvalidMapping,
    /// `flowy:duration` is no whole number of working days from 1 to
    /// [`MAX_DURATION_DAYS`], or sits on an automatic or call task (ADR 22).
    InvalidDuration,
    /// A call task starts a flow that does not exist, is archived, has no version
    /// or is this flow itself (checked by the Store).
    UnknownCalledFlow,
    /// Only a hint, never blocks a deploy: a task uses a deleted element (issue #66).
    DeletedElement,
    /// Only a hint, never blocks a deploy: a task uses a deleted data field (issue #66).
    DeletedDataField,
    /// A locked process lets everyone start or work: a lane of `everyone` or a
    /// task outside lanes (checked by the Store, ADR 14).
    EveryoneInLockedProcess,
    Unreachable,
    DeadEnd,
}

/// Something in the document that prevents the engine from running it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub code: ProblemCode,
    /// Id of the BPMN element concerned, if the problem belongs to one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element_id: Option<String>,
    /// English explanation for developers and logs.
    pub message: String,
}

impl Problem {
    /// Creates a problem; `element_id` names the BPMN element concerned, if any.
    pub fn new(code: ProblemCode, element_id: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            code,
            element_id: element_id.map(str::to_owned),
            message: message.into(),
        }
    }
}

/// Parses BPMN 2.0 XML and checks it against the supported subset.
///
/// DTDs are rejected, so external entities cannot be used to read files (XXE).
///
/// # Errors
///
/// Returns every [`Problem`] found if the document is not valid XML, not BPMN,
/// or uses anything outside the supported subset.
pub fn parse(xml: &str) -> Result<ProcessModel, Vec<Problem>> {
    let model = read::read(xml)?;
    let problems = check::check(&model);
    if problems.is_empty() {
        Ok(model)
    } else {
        Err(problems)
    }
}
