//! Structural checks on a model whose elements are all supported: events,
//! references, number of flows per node and reachability.

use std::collections::{HashSet, VecDeque};

use crate::{Node, NodeKind, Problem, ProblemCode, ProcessModel};

pub(crate) fn check(model: &ProcessModel) -> Vec<Problem> {
    let mut problems = Vec::new();
    check_events(model, &mut problems);
    check_references(model, &mut problems);
    // The remaining checks follow flows and need sound references and one start event.
    if problems.is_empty() {
        for node in &model.nodes {
            check_flow_count(model, node, &mut problems);
        }
        check_reachability(model, &mut problems);
    }
    crate::automation::check(model, &mut problems);
    crate::call::check(model, &mut problems);
    problems
}

fn check_events(model: &ProcessModel, problems: &mut Vec<Problem>) {
    let starts = count(model, NodeKind::StartEvent);
    if starts != 1 {
        problems.push(Problem::new(
            ProblemCode::StartEventCount,
            None,
            format!("The process needs exactly one start event, found {starts}."),
        ));
    }
    if count(model, NodeKind::EndEvent) == 0 {
        problems.push(Problem::new(
            ProblemCode::EndEventMissing,
            None,
            "The process needs at least one end event.",
        ));
    }
}

fn check_references(model: &ProcessModel, problems: &mut Vec<Problem>) {
    for flow in &model.flows {
        for reference in [&flow.source, &flow.target] {
            if model.node(reference).is_none() {
                problems.push(Problem::new(
                    ProblemCode::UnknownFlowReference,
                    Some(&flow.id),
                    format!(
                        "The sequence flow points to `{reference}`, which is not a supported node."
                    ),
                ));
            }
        }
    }
}

fn check_flow_count(model: &ProcessModel, node: &Node, problems: &mut Vec<Problem>) {
    let incoming = model.incoming(&node.id).count();
    let outgoing = model.outgoing(&node.id).count();
    let rule = match node.kind {
        NodeKind::StartEvent if incoming > 0 || outgoing != 1 => {
            Some("A start event has no incoming and exactly one outgoing flow.")
        }
        NodeKind::EndEvent if incoming == 0 || outgoing > 0 => {
            Some("An end event has at least one incoming and no outgoing flow.")
        }
        NodeKind::UserTask | NodeKind::Automatic | NodeKind::Call
            if incoming == 0 || outgoing != 1 =>
        {
            Some(
                "A task has at least one incoming and exactly one outgoing flow; use a gateway to branch.",
            )
        }
        NodeKind::ExclusiveGateway if incoming == 0 || outgoing == 0 => {
            Some("An exclusive gateway has at least one incoming and one outgoing flow.")
        }
        NodeKind::ParallelGateway if incoming == 0 || outgoing == 0 => {
            Some("A parallel gateway has at least one incoming and one outgoing flow.")
        }
        NodeKind::ParallelGateway if incoming > 1 && outgoing > 1 => {
            Some("A parallel gateway either splits or joins; use two gateways for both.")
        }
        _ => None,
    };
    if let Some(rule) = rule {
        problems.push(Problem::new(
            ProblemCode::InvalidFlowCount,
            Some(&node.id),
            rule,
        ));
    }

    if node.kind == NodeKind::ExclusiveGateway && outgoing > 1 {
        for flow in model.outgoing(&node.id).filter(|flow| flow.name.is_none()) {
            problems.push(Problem::new(
                ProblemCode::UnnamedChoice,
                Some(&flow.id),
                "Each path leaving an exclusive gateway needs a name: it is the choice the user sees.",
            ));
        }
    }
}

/// Every node must be reachable from the start event and lead to an end event.
fn check_reachability(model: &ProcessModel, problems: &mut Vec<Problem>) {
    let start = model.start_event();
    let reachable = walk(model, [start.id.as_str()], |id| {
        model
            .outgoing(id)
            .map(|flow| flow.target.as_str())
            .collect()
    });
    let ends = model
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::EndEvent)
        .map(|node| node.id.as_str());
    let finishing = walk(model, ends, |id| {
        model
            .incoming(id)
            .map(|flow| flow.source.as_str())
            .collect()
    });

    for node in &model.nodes {
        if !reachable.contains(node.id.as_str()) {
            problems.push(Problem::new(
                ProblemCode::Unreachable,
                Some(&node.id),
                "No path leads from the start event to this element.",
            ));
        } else if !finishing.contains(node.id.as_str()) {
            problems.push(Problem::new(
                ProblemCode::DeadEnd,
                Some(&node.id),
                "No path leads from this element to an end event.",
            ));
        }
    }
}

/// Breadth-first walk from `starts`, following `next`; returns all visited node ids.
fn walk<'a>(
    model: &'a ProcessModel,
    starts: impl IntoIterator<Item = &'a str>,
    next: impl Fn(&'a str) -> Vec<&'a str>,
) -> HashSet<&'a str> {
    let mut visited: HashSet<&str> = HashSet::with_capacity(model.nodes.len());
    let mut queue: VecDeque<&str> = starts.into_iter().collect();
    while let Some(id) = queue.pop_front() {
        if visited.insert(id) {
            queue.extend(next(id));
        }
    }
    visited
}

fn count(model: &ProcessModel, kind: NodeKind) -> usize {
    model.nodes.iter().filter(|node| node.kind == kind).count()
}
