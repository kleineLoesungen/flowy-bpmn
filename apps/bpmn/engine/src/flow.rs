//! How tokens move through a model (ADR 12). Pure: no I/O, no database.
//!
//! One action (starting, completing a task) sends tokens along sequence flows
//! until each reaches a task, an end event or a parallel join that still waits.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use flowy_bpmn_model::{NodeKind, ProcessModel};
use serde::{Deserialize, Serialize};

/// Gateway id → id of the chosen outgoing sequence flow.
pub type Choices = BTreeMap<String, String>;

/// Parallel join id → tokens that arrived there and wait for the others.
pub type Joins = BTreeMap<String, i32>;

/// Most flows one action may follow; more means a loop without a task.
const MAX_FLOWS: usize = 10_000;

/// What one action changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Task nodes that open now, in the order they were reached.
    pub opened: Vec<String>,
    /// Tokens that reached an end event.
    pub ended: usize,
    /// The choices that were used, for the event log.
    pub used: Choices,
    /// Gateways and end events the tokens reached, for the instance view.
    pub passed: Vec<String>,
    /// Sequence flows the tokens followed, in order.
    pub flows: Vec<String>,
}

/// A choice the person must make: an exclusive gateway with several paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub gateway: String,
    pub name: Option<String>,
    pub options: Vec<Path>,
}

/// One path out of an exclusive gateway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Path {
    pub flow: String,
    pub name: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FlowError {
    /// A gateway was reached without a choice; lists every decision ahead.
    ChoiceRequired(Vec<Decision>),
    /// The choice for a gateway is not one of its outgoing flows.
    InvalidChoice { gateway: String, flow: String },
    /// The tokens cycled without reaching a task or an end.
    Endless,
}

/// Flows leaving the start event.
#[must_use]
pub fn start_flows(model: &ProcessModel) -> Vec<String> {
    outgoing_ids(model, &model.start_event().id)
}

/// Flows leaving a node, e.g. a task that was completed.
#[must_use]
pub fn outgoing_ids(model: &ProcessModel, node_id: &str) -> Vec<String> {
    model
        .outgoing(node_id)
        .map(|flow| flow.id.clone())
        .collect()
}

/// Moves tokens along `flows`. `joins` is updated only on success.
pub fn advance(
    model: &ProcessModel,
    flows: &[String],
    choices: &Choices,
    joins: &mut Joins,
) -> Result<Step, FlowError> {
    let mut waiting = joins.clone();
    let mut step = Step::default();
    let mut queue: VecDeque<String> = flows.iter().cloned().collect();
    let mut followed = 0;
    while let Some(flow_id) = queue.pop_front() {
        followed += 1;
        if followed > MAX_FLOWS {
            return Err(FlowError::Endless);
        }
        let Some(flow) = model.flows.iter().find(|flow| flow.id == flow_id) else {
            continue;
        };
        let Some(node) = model.node(&flow.target) else {
            continue;
        };
        step.flows.push(flow.id.clone());
        let task = matches!(
            node.kind,
            NodeKind::UserTask | NodeKind::Automatic | NodeKind::Call
        );
        if !task && !step.passed.contains(&node.id) {
            step.passed.push(node.id.clone());
        }
        match node.kind {
            // Automatic tasks open like tasks of people; the worker runs them (ADR 18).
            NodeKind::UserTask | NodeKind::Automatic | NodeKind::Call => {
                step.opened.push(node.id.clone());
            }
            NodeKind::EndEvent => step.ended += 1,
            // Never a target in a checked model.
            NodeKind::StartEvent => {}
            NodeKind::ExclusiveGateway => {
                let outgoing = outgoing_ids(model, &node.id);
                if let [only] = outgoing.as_slice() {
                    queue.push_back(only.clone());
                } else {
                    let Some(chosen) = choices.get(&node.id) else {
                        return Err(FlowError::ChoiceRequired(decisions(model, flows)));
                    };
                    if !outgoing.contains(chosen) {
                        return Err(FlowError::InvalidChoice {
                            gateway: node.id.clone(),
                            flow: chosen.clone(),
                        });
                    }
                    step.used.insert(node.id.clone(), chosen.clone());
                    queue.push_back(chosen.clone());
                }
            }
            NodeKind::ParallelGateway => {
                let incoming = model.incoming(&node.id).count();
                let arrived = waiting.entry(node.id.clone()).or_insert(0);
                *arrived += 1;
                if usize::try_from(*arrived).is_ok_and(|arrived| arrived >= incoming) {
                    waiting.remove(&node.id);
                    queue.extend(outgoing_ids(model, &node.id));
                }
            }
        }
    }
    *joins = waiting;
    Ok(step)
}

/// The exclusive gateways with several paths that tokens on `flows` may reach
/// before they hit a task or an end, in the order they are found.
#[must_use]
pub fn decisions(model: &ProcessModel, flows: &[String]) -> Vec<Decision> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut queue: VecDeque<&str> = flows
        .iter()
        .filter_map(|id| model.flows.iter().find(|flow| &flow.id == id))
        .map(|flow| flow.target.as_str())
        .collect();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = model.node(id) else {
            continue;
        };
        let gateway = matches!(
            node.kind,
            NodeKind::ExclusiveGateway | NodeKind::ParallelGateway
        );
        if !gateway {
            continue;
        }
        let outgoing: Vec<_> = model.outgoing(id).collect();
        if node.kind == NodeKind::ExclusiveGateway && outgoing.len() > 1 {
            found.push(Decision {
                gateway: node.id.clone(),
                name: node.name.clone(),
                options: outgoing
                    .iter()
                    .map(|flow| Path {
                        flow: flow.id.clone(),
                        name: flow.name.clone(),
                    })
                    .collect(),
            });
        }
        queue.extend(outgoing.iter().map(|flow| flow.target.as_str()));
    }
    found
}

/// A task that may open later in an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ahead {
    pub node_id: String,
    /// The first open decision on the way there, if any: then the task comes
    /// only if that path is chosen.
    pub condition: Option<Condition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Condition {
    pub gateway: String,
    pub decision: Option<String>,
    pub path: Option<String>,
}

/// Tasks reachable from the open tasks, nearest first, without the open ones.
/// A task reached without passing a decision is certain; one reached only
/// behind a decision carries the first such decision.
#[must_use]
pub fn ahead(model: &ProcessModel, open: &[String]) -> Vec<Ahead> {
    let mut best: BTreeMap<String, Option<Condition>> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut queue: VecDeque<(String, Option<Condition>)> = open
        .iter()
        .flat_map(|node| outgoing_ids(model, node))
        .map(|flow| (flow, None))
        .collect();
    while let Some((flow_id, condition)) = queue.pop_front() {
        let Some(flow) = model.flows.iter().find(|flow| flow.id == flow_id) else {
            continue;
        };
        let Some(node) = model.node(&flow.target) else {
            continue;
        };
        // Visit each node once, or a second time if now reached without a condition.
        match best.get(&node.id) {
            Some(None) => continue,
            Some(Some(_)) if condition.is_some() => continue,
            _ => {}
        }
        if !best.contains_key(&node.id) {
            order.push(node.id.clone());
        }
        best.insert(node.id.clone(), condition.clone());
        let outgoing: Vec<_> = model.outgoing(&node.id).collect();
        match node.kind {
            NodeKind::EndEvent | NodeKind::StartEvent => {}
            NodeKind::ExclusiveGateway if outgoing.len() > 1 => {
                for path in outgoing {
                    let condition = condition.clone().or_else(|| {
                        Some(Condition {
                            gateway: node.id.clone(),
                            decision: node.name.clone(),
                            path: path.name.clone(),
                        })
                    });
                    queue.push_back((path.id.clone(), condition));
                }
            }
            _ => queue.extend(
                outgoing
                    .iter()
                    .map(|path| (path.id.clone(), condition.clone())),
            ),
        }
    }
    order
        .into_iter()
        .filter(|id| !open.contains(id))
        .filter(|id| {
            model
                .node(id)
                .is_some_and(|node| matches!(node.kind, NodeKind::UserTask | NodeKind::Call))
        })
        .map(|id| Ahead {
            condition: best.remove(&id).flatten(),
            node_id: id,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPROVAL: &str = include_str!("../../model/tests/fixtures/approval.bpmn");

    /// start → T1 → split → (A, B) → join → choice → yes: T2 → end / no: end
    const FORK: &str = r#"<?xml version="1.0"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" id="D" targetNamespace="t">
<bpmn:process id="P">
<bpmn:startEvent id="S" />
<bpmn:userTask id="T1" />
<bpmn:parallelGateway id="Split" />
<bpmn:userTask id="A" />
<bpmn:userTask id="B" />
<bpmn:parallelGateway id="Join" />
<bpmn:exclusiveGateway id="Ok" name="Passt?" />
<bpmn:userTask id="T2" />
<bpmn:endEvent id="E1" />
<bpmn:endEvent id="E2" />
<bpmn:sequenceFlow id="f1" sourceRef="S" targetRef="T1" />
<bpmn:sequenceFlow id="f2" sourceRef="T1" targetRef="Split" />
<bpmn:sequenceFlow id="f3" sourceRef="Split" targetRef="A" />
<bpmn:sequenceFlow id="f4" sourceRef="Split" targetRef="B" />
<bpmn:sequenceFlow id="f5" sourceRef="A" targetRef="Join" />
<bpmn:sequenceFlow id="f6" sourceRef="B" targetRef="Join" />
<bpmn:sequenceFlow id="f7" sourceRef="Join" targetRef="Ok" />
<bpmn:sequenceFlow id="yes" name="Ja" sourceRef="Ok" targetRef="T2" />
<bpmn:sequenceFlow id="no" name="Nein" sourceRef="Ok" targetRef="E2" />
<bpmn:sequenceFlow id="f8" sourceRef="T2" targetRef="E1" />
</bpmn:process>
</bpmn:definitions>"#;

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn forks_and_joins_parallel_paths() {
        let model = flowy_bpmn_model::parse(FORK).unwrap();
        let mut joins = Joins::new();
        let step = advance(&model, &start_flows(&model), &Choices::new(), &mut joins).unwrap();
        assert_eq!(step.opened, ids(&["T1"]));

        let step = advance(
            &model,
            &outgoing_ids(&model, "T1"),
            &Choices::new(),
            &mut joins,
        );
        assert_eq!(step.unwrap().opened, ids(&["A", "B"]));

        // The first branch waits at the join; nothing to decide yet.
        let step = advance(
            &model,
            &outgoing_ids(&model, "A"),
            &Choices::new(),
            &mut joins,
        )
        .unwrap();
        assert_eq!(step.opened, Vec::<String>::new());
        assert_eq!(step.passed, ids(&["Join"]));
        assert_eq!(step.flows, ids(&["f5"]));
        assert_eq!(joins, Joins::from([("Join".to_owned(), 1)]));

        // The second one passes the join and reaches the choice.
        let after_b = outgoing_ids(&model, "B");
        let error = advance(&model, &after_b, &Choices::new(), &mut joins).unwrap_err();
        let FlowError::ChoiceRequired(decisions) = error else {
            panic!("expected a required choice");
        };
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].gateway, "Ok");
        assert_eq!(decisions[0].name.as_deref(), Some("Passt?"));
        let names: Vec<_> = decisions[0]
            .options
            .iter()
            .map(|o| o.name.clone())
            .collect();
        assert_eq!(names, [Some("Ja".to_owned()), Some("Nein".to_owned())]);
        assert_eq!(joins.get("Join"), Some(&1), "unchanged after an error");

        let choices = Choices::from([("Ok".to_owned(), "no".to_owned())]);
        let step = advance(&model, &after_b, &choices, &mut joins).unwrap();
        assert_eq!(step.opened, Vec::<String>::new());
        assert_eq!(step.ended, 1);
        assert_eq!(step.used, choices);
        assert_eq!(step.passed, ids(&["Join", "Ok", "E2"]));
        assert_eq!(step.flows, ids(&["f6", "f7", "no"]));
        assert_eq!(joins, Joins::new());
    }

    #[test]
    fn looks_ahead_and_marks_tasks_behind_a_decision() {
        let model = flowy_bpmn_model::parse(FORK).unwrap();
        let ahead_of_t1 = ahead(&model, &ids(&["T1"]));
        let found: Vec<_> = ahead_of_t1
            .iter()
            .map(|task| {
                (
                    task.node_id.as_str(),
                    task.condition.as_ref().map(|c| c.path.clone()),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("A", None),
                ("B", None),
                ("T2", Some(Some("Ja".to_owned())))
            ]
        );
        assert_eq!(
            ahead_of_t1[2]
                .condition
                .as_ref()
                .unwrap()
                .decision
                .as_deref(),
            Some("Passt?")
        );
        // Open tasks are not listed again.
        let found: Vec<_> = ahead(&model, &ids(&["A", "B"]))
            .into_iter()
            .map(|task| task.node_id)
            .collect();
        assert_eq!(found, ids(&["T2"]));
        assert_eq!(ahead(&model, &ids(&["T2"])), Vec::new());
    }

    #[test]
    fn rejects_a_path_the_gateway_does_not_have() {
        let model = flowy_bpmn_model::parse(FORK).unwrap();
        let mut joins = Joins::from([("Join".to_owned(), 1)]);
        let choices = Choices::from([("Ok".to_owned(), "f1".to_owned())]);
        let error = advance(&model, &outgoing_ids(&model, "B"), &choices, &mut joins);
        assert_eq!(
            error,
            Err(FlowError::InvalidChoice {
                gateway: "Ok".to_owned(),
                flow: "f1".to_owned()
            })
        );
    }

    #[test]
    fn lists_decisions_ahead_of_a_task() {
        let model = flowy_bpmn_model::parse(APPROVAL).unwrap();
        let review = outgoing_ids(&model, "Review");
        let ahead = decisions(&model, &review);
        assert_eq!(ahead.len(), 1);
        assert!(ahead[0].options.len() > 1);
        assert!(ahead[0].options.iter().all(|option| option.name.is_some()));
        assert_eq!(
            decisions(&model, &start_flows(&model)),
            Vec::<Decision>::new()
        );
    }

    #[test]
    fn stops_loops_without_a_task() {
        let xml = r#"<?xml version="1.0"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" id="D" targetNamespace="t">
<bpmn:process id="P">
<bpmn:startEvent id="S" />
<bpmn:exclusiveGateway id="G1" />
<bpmn:exclusiveGateway id="G2" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="f1" sourceRef="S" targetRef="G1" />
<bpmn:sequenceFlow id="f2" sourceRef="G1" targetRef="G2" />
<bpmn:sequenceFlow id="back" name="Zurück" sourceRef="G2" targetRef="G1" />
<bpmn:sequenceFlow id="out" name="Fertig" sourceRef="G2" targetRef="E" />
</bpmn:process>
</bpmn:definitions>"#;
        let model = flowy_bpmn_model::parse(xml).unwrap();
        let choices = Choices::from([("G2".to_owned(), "back".to_owned())]);
        let result = advance(&model, &start_flows(&model), &choices, &mut Joins::new());
        assert_eq!(result, Err(FlowError::Endless));
    }
}
