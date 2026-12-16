//! Reads the XML document into a [`ProcessModel`] and reports every element
//! outside the supported subset.

use crate::durations::Duration;
use std::collections::HashSet;

use roxmltree::{Document, Node as XmlNode, ParsingOptions};

use crate::standard::LaneOwner;

use crate::{
    BPMN_DI_NS, BPMN_MODEL_NS, DataRef, FLOWY_NS, Lane as ModelLane, Node, NodeKind, Performer,
    Problem, ProblemCode, ProcessModel, SequenceFlow,
};

/// Hint appended to messages about unsupported elements.
const SUPPORTED: &str = "supported are start and end events, tasks, webhook, mail and document tasks, call tasks, exclusive and parallel gateways";

/// Elements that change nothing in a flow done by people. Other tools write them
/// often, so a file from elsewhere must not fail because of them (ADR 21): they
/// are accepted and ignored, like comments.
const WITHOUT_BEHAVIOUR: [&str; 12] = [
    "documentation",
    "extensionElements",
    "textAnnotation",
    "association",
    "group",
    "dataObject",
    "dataObjectReference",
    "dataStoreReference",
    "property",
    "itemDefinition",
    "message",
    "resource",
];

/// What may stand on `definitions` besides processes and collaborations;
/// `category` and `dataStore` are what groups and data stores refer to.
const DEFINITIONS_WITHOUT_BEHAVIOUR: [&str; 2] = ["category", "dataStore"];

/// A lane as written in the document, before nodes are assigned to it.
struct Lane {
    id: Option<String>,
    name: Option<String>,
    role: Option<String>,
    performer: Option<Performer>,
    node_ids: Vec<String>,
}

/// Collects ids and the problems found while reading.
#[derive(Default)]
struct Reader {
    ids: HashSet<String>,
    problems: Vec<Problem>,
}

pub(crate) fn read(xml: &str) -> Result<ProcessModel, Vec<Problem>> {
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(xml, options).map_err(|error| {
        vec![Problem::new(
            ProblemCode::InvalidXml,
            None,
            format!("The document is not valid XML: {error}."),
        )]
    })?;

    let definitions = document.root_element();
    if !is_bpmn(definitions, "definitions") {
        return Err(vec![Problem::new(
            ProblemCode::NotBpmn,
            None,
            "The root element must be `definitions` in the BPMN 2.0 namespace.",
        )]);
    }

    let mut reader = Reader::default();
    let mut processes = Vec::new();
    for child in definitions.children().filter(XmlNode::is_element) {
        match (child.tag_name().namespace(), child.tag_name().name()) {
            (Some(BPMN_MODEL_NS), "process") => processes.push(child),
            (Some(BPMN_MODEL_NS), "collaboration") => reader.read_collaboration(child),
            (Some(BPMN_MODEL_NS), name)
                if WITHOUT_BEHAVIOUR.contains(&name)
                    || DEFINITIONS_WITHOUT_BEHAVIOUR.contains(&name) => {}
            (Some(BPMN_DI_NS), _) => {}
            _ => reader.unsupported(child),
        }
    }

    let [process] = processes.as_slice() else {
        reader.problems.push(Problem::new(
            ProblemCode::ProcessCount,
            None,
            format!(
                "The document must contain exactly one process, found {}.",
                processes.len()
            ),
        ));
        return Err(reader.problems);
    };

    let model = reader.read_process(*process);
    if reader.problems.is_empty() {
        Ok(model)
    } else {
        Err(reader.problems)
    }
}

impl Reader {
    fn read_collaboration(&mut self, collaboration: XmlNode) {
        for child in collaboration.children().filter(XmlNode::is_element) {
            let ignored = child.tag_name().namespace() == Some(BPMN_MODEL_NS)
                && WITHOUT_BEHAVIOUR.contains(&child.tag_name().name());
            if !(is_bpmn(child, "participant") || ignored) {
                self.unsupported(child);
            }
        }
    }

    fn read_process(&mut self, process: XmlNode) -> ProcessModel {
        let mut nodes = Vec::new();
        let mut flows = Vec::new();
        let mut lanes = Vec::new();

        for child in process.children().filter(XmlNode::is_element) {
            if child.tag_name().namespace() != Some(BPMN_MODEL_NS) {
                self.unsupported(child);
                continue;
            }
            match child.tag_name().name() {
                "startEvent" => nodes.extend(self.read_event(child, NodeKind::StartEvent)),
                "endEvent" => nodes.extend(self.read_event(child, NodeKind::EndEvent)),
                // Every step is done by a person in v1, so plain and manual tasks are user tasks.
                "userTask" | "task" | "manualTask" => nodes.extend(self.read_user_task(child)),
                "serviceTask" | "sendTask" => nodes.extend(self.read_automatic_task(child)),
                "callActivity" => nodes.extend(self.read_call_task(child)),
                "exclusiveGateway" => {
                    nodes.extend(self.read_node(child, NodeKind::ExclusiveGateway));
                }
                "parallelGateway" => nodes.extend(self.read_node(child, NodeKind::ParallelGateway)),
                "sequenceFlow" => flows.extend(self.read_flow(child)),
                "laneSet" => lanes.extend(self.read_lanes(child)),
                name if WITHOUT_BEHAVIOUR.contains(&name) => {}
                _ => self.unsupported(child),
            }
        }

        self.assign_lanes(&mut nodes, &lanes);

        ProcessModel {
            id: process.attribute("id").unwrap_or_default().to_owned(),
            name: name_of(process),
            nodes,
            flows,
            fixed: fixed_fields(process),
            lanes: lanes
                .into_iter()
                .filter_map(|lane| {
                    Some(ModelLane {
                        id: lane.id?,
                        name: lane.name,
                        role: lane.role,
                        performer: lane.performer,
                    })
                })
                .collect(),
        }
    }

    fn read_node(&mut self, element: XmlNode, kind: NodeKind) -> Option<Node> {
        let id = self.id_of(element)?;
        Some(Node {
            id,
            name: name_of(element),
            kind,
            role: None,
            performer: None,
            element: None,
            data: Vec::new(),
            automation: None,
            call: None,
            duration: None,
        })
    }

    /// The working days of a task done or started by a person (ADR 22).
    fn read_duration(&mut self, element: XmlNode) -> Option<Duration> {
        let value = flowy_attribute(element, "duration")?;
        let duration = Duration::parse(value);
        if duration.is_none() {
            self.problems.push(Problem::new(
                ProblemCode::InvalidDuration,
                element.attribute("id"),
                format!(
                    "`flowy:duration` must be working days in quarters from 0.25 to {} \
                     or whole hours like `PT4H` up to {}, not `{value}`.",
                    crate::durations::MAX_DAYS,
                    crate::durations::MAX_HOURS
                ),
            ));
        }
        duration
    }

    fn read_event(&mut self, element: XmlNode, kind: NodeKind) -> Option<Node> {
        for child in element.children().filter(XmlNode::is_element) {
            let name = child.tag_name().name();
            if name.ends_with("EventDefinition") {
                self.problems.push(Problem::new(
                    ProblemCode::UnsupportedEventDefinition,
                    element.attribute("id"),
                    format!("`{name}` is not supported; only plain start and end events are."),
                ));
            }
        }
        self.read_node(element, kind)
    }

    fn read_user_task(&mut self, element: XmlNode) -> Option<Node> {
        for child in element.children().filter(XmlNode::is_element) {
            let name = child.tag_name().name();
            if name.ends_with("LoopCharacteristics") {
                self.problems.push(Problem::new(
                    ProblemCode::UnsupportedElement,
                    element.attribute("id"),
                    format!("Loops and multi-instance tasks (`{name}`) are not supported."),
                ));
            }
        }
        let mut node = self.read_node(element, NodeKind::UserTask)?;
        node.element = flowy_attribute(element, "element").map(str::to_owned);
        node.data = self.read_data(element);
        node.duration = self.read_duration(element);
        Some(node)
    }

    /// A webhook, mail or document task (ADR 18); its data fields are those a
    /// webhook fills from its response.
    fn read_automatic_task(&mut self, element: XmlNode) -> Option<Node> {
        let mut node = self.read_node(element, NodeKind::Automatic)?;
        // The engine runs them at once; a time to do them means nothing (ADR 22).
        if flowy_attribute(element, "duration").is_some() {
            self.problems.push(Problem::new(
                ProblemCode::InvalidDuration,
                Some(&node.id),
                "Automatic tasks run at once and have no `flowy:duration`.",
            ));
        }
        match crate::automation::read(element) {
            Ok(automation) => node.automation = Some(automation),
            Err(message) => self.problems.push(Problem::new(
                ProblemCode::InvalidAutomation,
                Some(&node.id),
                message,
            )),
        }
        node.data = self.read_data(element);
        Some(node)
    }

    /// A call task (ADR 19); its data fields are those that come back at the end.
    fn read_call_task(&mut self, element: XmlNode) -> Option<Node> {
        let mut node = self.read_node(element, NodeKind::Call)?;
        match crate::call::read(element) {
            Ok(call) => node.call = Some(call),
            Err(message) => self.problems.push(Problem::new(
                ProblemCode::InvalidCall,
                Some(&node.id),
                message,
            )),
        }
        node.data = self.read_data(element);
        // It takes as long as the flow it starts, not a time set by hand (ADR 22).
        if flowy_attribute(element, "duration").is_some() {
            self.problems.push(Problem::new(
                ProblemCode::InvalidDuration,
                Some(&node.id),
                "Call tasks take as long as the flow they start and have no `flowy:duration`.",
            ));
        }
        Some(node)
    }

    /// The data fields of a task (ADR 16, issue #93): its data associations,
    /// or `flowy:data` in documents from before.
    fn read_data(&mut self, task: XmlNode) -> Vec<DataRef> {
        let mut data: Vec<DataRef> = Vec::new();
        for written in crate::standard::task_data(task) {
            let Some(entry) = written.data_ref() else {
                self.problems.push(Problem::new(
                    ProblemCode::InvalidDataUse,
                    task.attribute("id"),
                    "`flowy:data` needs a `field` and `use` of `enter` or `show`.",
                ));
                continue;
            };
            if data.iter().any(|known| known.field == entry.field) {
                self.problems.push(Problem::new(
                    ProblemCode::InvalidDataUse,
                    task.attribute("id"),
                    format!(
                        "The data field `{}` is used twice in this task.",
                        entry.field
                    ),
                ));
                continue;
            }
            data.push(entry);
        }
        data
    }

    fn read_flow(&mut self, element: XmlNode) -> Option<SequenceFlow> {
        let id = self.id_of(element)?;
        if element
            .children()
            .any(|child| is_bpmn(child, "conditionExpression"))
        {
            self.problems.push(Problem::new(
                ProblemCode::ConditionNotSupported,
                Some(&id),
                "Conditions are not supported; the user picks the path at an exclusive gateway.",
            ));
        }
        let (Some(source), Some(target)) = (
            element.attribute("sourceRef"),
            element.attribute("targetRef"),
        ) else {
            self.problems.push(Problem::new(
                ProblemCode::UnknownFlowReference,
                Some(&id),
                "A sequence flow needs both `sourceRef` and `targetRef`.",
            ));
            return None;
        };
        Some(SequenceFlow {
            name: name_of(element),
            source: source.to_owned(),
            target: target.to_owned(),
            id,
        })
    }

    fn read_lanes(&mut self, lane_set: XmlNode) -> Vec<Lane> {
        let mut lanes = Vec::new();
        for lane in lane_set.children().filter(|child| is_bpmn(*child, "lane")) {
            let mut node_ids = Vec::new();
            for child in lane.children().filter(XmlNode::is_element) {
                match child.tag_name().name() {
                    "flowNodeRef" => node_ids.extend(child.text().map(|id| id.trim().to_owned())),
                    "childLaneSet" => self.problems.push(Problem::new(
                        ProblemCode::UnsupportedElement,
                        lane.attribute("id"),
                        "Nested lanes are not supported.",
                    )),
                    _ => {}
                }
            }
            if flowy_attribute(lane, "role").is_some()
                && flowy_attribute(lane, "performer").is_some()
            {
                self.problems.push(Problem::new(
                    ProblemCode::LaneRoleAndPerformer,
                    lane.attribute("id"),
                    "A lane has either a role (flowy:role) or a performer (flowy:performer), not both.",
                ));
            }
            let (role, performer) = match crate::standard::lane_owners(lane) {
                (LaneOwner::None, older) => self.lane_owner(lane, older),
                (standard, LaneOwner::None) => self.lane_owner(lane, standard),
                (standard, older) => {
                    if standard != older {
                        self.problems.push(Problem::new(
                            ProblemCode::LaneRoleAndPerformer,
                            lane.attribute("id"),
                            "The lane names two different roles or performers (`partitionElementRef` and `flowy:role`/`flowy:performer`).",
                        ));
                    }
                    self.lane_owner(lane, standard)
                }
            };
            lanes.push(Lane {
                id: self.id_of(lane),
                name: name_of(lane),
                role,
                performer,
                node_ids,
            });
        }
        lanes
    }

    /// The role or performer a lane names; an unknown performer is reported.
    fn lane_owner(
        &mut self,
        lane: XmlNode,
        owner: LaneOwner,
    ) -> (Option<String>, Option<Performer>) {
        match owner {
            LaneOwner::Role(key) => (Some(key.to_owned()), None),
            LaneOwner::None => (None, None),
            LaneOwner::Performer(key) => {
                let performer = Performer::from_key(key);
                if performer.is_none() {
                    self.problems.push(Problem::new(
                        ProblemCode::UnknownPerformer,
                        lane.attribute("id"),
                        format!("Unknown performer `{key}`; supported is `creator-supervisor`."),
                    ));
                }
                (None, performer)
            }
        }
    }

    /// Gives each node the role or performer of its lane. Reports lanes with
    /// tasks but neither, because they decide who may complete the tasks
    /// (ADR 5, ADR 8, ADR 10), and a start event outside a role's lane,
    /// because the role decides who may start (ADR 9).
    fn assign_lanes(&mut self, nodes: &mut [Node], lanes: &[Lane]) {
        for lane in lanes {
            let holds = |kind: NodeKind| {
                nodes
                    .iter()
                    .any(|node| node.kind == kind && lane.node_ids.contains(&node.id))
            };
            if lane.role.is_none() && lane.performer.is_none() && holds(NodeKind::UserTask) {
                self.problems.push(Problem::new(
                    ProblemCode::LaneWithoutRole,
                    lane.id.as_deref(),
                    "A lane with tasks needs a role (flowy:role) or a performer (flowy:performer): it decides who may complete them.",
                ));
            }
            if lane.role.is_none() && lane.performer.is_some() && holds(NodeKind::StartEvent) {
                self.problems.push(Problem::new(
                    ProblemCode::StartLaneWithoutRole,
                    lane.id.as_deref(),
                    "The start event needs a lane with a role: the role decides who may start the process.",
                ));
            }
            for node in nodes
                .iter_mut()
                .filter(|node| lane.node_ids.contains(&node.id))
            {
                node.role.clone_from(&lane.role);
                node.performer = lane.performer;
            }
        }
    }

    /// Returns the element's id and reports a missing or repeated one.
    fn id_of(&mut self, element: XmlNode) -> Option<String> {
        let Some(id) = element.attribute("id").filter(|id| !id.is_empty()) else {
            self.problems.push(Problem::new(
                ProblemCode::MissingId,
                None,
                format!("A `{}` element has no id.", element.tag_name().name()),
            ));
            return None;
        };
        if !self.ids.insert(id.to_owned()) {
            self.problems.push(Problem::new(
                ProblemCode::DuplicateId,
                Some(id),
                format!("The id `{id}` is used more than once."),
            ));
        }
        Some(id.to_owned())
    }

    fn unsupported(&mut self, element: XmlNode) {
        self.problems.push(Problem::new(
            ProblemCode::UnsupportedElement,
            element.attribute("id"),
            format!(
                "`{}` is not supported; {SUPPORTED}.",
                element.tag_name().name()
            ),
        ));
    }
}

pub(crate) fn is_bpmn(element: XmlNode, name: &str) -> bool {
    element.is_element()
        && element.tag_name().namespace() == Some(BPMN_MODEL_NS)
        && element.tag_name().name() == name
}

/// Returns the trimmed `name` attribute, or `None` if it is missing or blank.
fn name_of(element: XmlNode) -> Option<String> {
    element
        .attribute("name")
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// The flowy elements with the given name in an element's `extensionElements`.
pub(crate) fn flowy_extensions<'a, 'input: 'a>(
    element: XmlNode<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = XmlNode<'a, 'input>> + 'a {
    element
        .children()
        .filter(|child| is_bpmn(*child, "extensionElements"))
        .flat_map(|extensions| extensions.children())
        .filter(move |child| {
            child.tag_name().namespace() == Some(FLOWY_NS) && child.tag_name().name() == name
        })
}

/// Keys from `<flowy:fixed field="…"/>` in the process's `extensionElements`.
pub(crate) fn fixed_fields(process: XmlNode) -> Vec<String> {
    let mut fixed: Vec<String> = Vec::new();
    for entry in flowy_extensions(process, "fixed") {
        if let Some(field) = entry
            .attribute("field")
            .map(str::trim)
            .filter(|field| !field.is_empty())
            && !fixed.iter().any(|known| known == field)
        {
            fixed.push(field.to_owned());
        }
    }
    fixed
}

/// A non-empty flowy attribute of an element, trimmed.
pub(crate) fn flowy_attribute<'a>(element: XmlNode<'a, '_>, name: &str) -> Option<&'a str> {
    element
        .attribute((FLOWY_NS, name))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}
