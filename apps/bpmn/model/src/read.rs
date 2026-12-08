//! Reads the XML document into a [`ProcessModel`] and reports every element
//! outside the supported subset.

use std::collections::HashSet;

use roxmltree::{Document, Node as XmlNode, ParsingOptions};

use crate::{
    BPMN_DI_NS, BPMN_MODEL_NS, FLOWY_NS, Lane as ModelLane, Node, NodeKind, Problem, ProblemCode,
    ProcessModel, SequenceFlow,
};

/// Hint appended to messages about unsupported elements.
const SUPPORTED: &str =
    "supported are start and end events, tasks, exclusive and parallel gateways";

/// A lane as written in the document, before nodes are assigned to it.
struct Lane {
    id: Option<String>,
    name: Option<String>,
    role: Option<String>,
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
            (Some(BPMN_MODEL_NS), "documentation" | "extensionElements")
            | (Some(BPMN_DI_NS), _) => {}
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
            if !(is_bpmn(child, "participant")
                || is_bpmn(child, "documentation")
                || is_bpmn(child, "extensionElements"))
            {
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
                "exclusiveGateway" => {
                    nodes.extend(self.read_node(child, NodeKind::ExclusiveGateway));
                }
                "parallelGateway" => nodes.extend(self.read_node(child, NodeKind::ParallelGateway)),
                "sequenceFlow" => flows.extend(self.read_flow(child)),
                "laneSet" => lanes.extend(self.read_lanes(child)),
                "documentation" | "extensionElements" | "textAnnotation" | "association" => {}
                _ => self.unsupported(child),
            }
        }

        self.assign_lanes(&mut nodes, &lanes);

        ProcessModel {
            id: process.attribute("id").unwrap_or_default().to_owned(),
            name: name_of(process),
            nodes,
            flows,
            lanes: lanes
                .into_iter()
                .filter_map(|lane| {
                    Some(ModelLane {
                        id: lane.id?,
                        name: lane.name,
                        role: lane.role,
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
        })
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
        self.read_node(element, NodeKind::UserTask)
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
            lanes.push(Lane {
                id: self.id_of(lane),
                name: name_of(lane),
                role: lane
                    .attribute((FLOWY_NS, "role"))
                    .map(str::trim)
                    .filter(|role| !role.is_empty())
                    .map(str::to_owned),
                node_ids,
            });
        }
        lanes
    }

    /// Gives each node the role of its lane and reports lanes with tasks but no
    /// role, because the role decides who may complete the tasks (ADR 5, ADR 8).
    fn assign_lanes(&mut self, nodes: &mut [Node], lanes: &[Lane]) {
        for lane in lanes {
            let holds_user_task = nodes
                .iter()
                .any(|node| node.kind == NodeKind::UserTask && lane.node_ids.contains(&node.id));
            if lane.role.is_none() && holds_user_task {
                self.problems.push(Problem::new(
                    ProblemCode::LaneWithoutRole,
                    lane.id.as_deref(),
                    "A lane with tasks needs a role (flowy:role): it decides who may complete them.",
                ));
            }
            for node in nodes
                .iter_mut()
                .filter(|node| lane.node_ids.contains(&node.id))
            {
                node.role.clone_from(&lane.role);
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

fn is_bpmn(element: XmlNode, name: &str) -> bool {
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
