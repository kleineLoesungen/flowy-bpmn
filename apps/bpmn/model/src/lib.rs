//! BPMN model of flowy.
//!
//! [`parse`] reads a BPMN 2.0 XML document and checks that it only uses the
//! subset the engine can run (ADR 3): one process with start and end events,
//! tasks done by people (user, manual or plain tasks), exclusive and parallel
//! gateways, sequence flows and lanes.
//! The result is either a [`ProcessModel`] the engine can work with or the full
//! list of [`Problem`]s, so a modeller can fix everything in one go.
//!
//! This crate has no I/O and is shared by the Store (validation on deploy) and
//! the Engine (running instances).

mod check;
mod read;

use serde::Serialize;

/// Namespace of BPMN 2.0 model elements.
pub const BPMN_MODEL_NS: &str = "http://www.omg.org/spec/BPMN/20100524/MODEL";
/// Namespace of BPMN 2.0 diagram interchange (shapes and edges).
pub const BPMN_DI_NS: &str = "http://www.omg.org/spec/BPMN/20100524/DI";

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
}

/// A flow node of the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: String,
    pub name: Option<String>,
    pub kind: NodeKind,
    /// Name of the lane the node lies in; for user tasks this is the group that may complete it.
    pub lane: Option<String>,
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
    UnnamedLane,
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
    fn new(code: ProblemCode, element_id: Option<&str>, message: impl Into<String>) -> Self {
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
