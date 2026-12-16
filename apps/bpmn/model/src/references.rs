//! What a document refers to, read leniently so that unfinished drafts count
//! too: the roles of its lanes, the catalog elements of its tasks and what is
//! open to everyone. The Store uses this to filter and search processes and to
//! keep `everyone` out of locked ones (ADR 14).

use std::collections::{BTreeSet, HashSet};

use roxmltree::{Document, Node as XmlNode, ParsingOptions};

use crate::read::{fixed_fields, flowy_attribute, flowy_extensions, is_bpmn};
use crate::standard::{LaneOwner, lane_owner, task_field_keys};

/// Keys a document refers to, each sorted and without duplicates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct References {
    /// Roles of lanes (`partitionElementRef` or `flowy:role`).
    pub roles: Vec<String>,
    /// Catalog elements of tasks (`flowy:element`).
    pub elements: Vec<String>,
    /// Ids of start events and tasks open to everyone: in a lane of the role
    /// `everyone` or in no lane with a role or performer (ADR 12).
    pub everyone: Vec<String>,
    /// Data fields used by tasks (data associations or `flowy:data`), fixed by
    /// the process (`flowy:fixed`, ADR 16)
    /// or handed over by call tasks (`flowy:send`, `flowy:receive`, issue #72).
    pub data_fields: Vec<String>,
}

/// The role every signed-in user has.
pub(crate) const EVERYONE: &str = "everyone";

/// Elements that decide who starts or works: start events and tasks.
const PEOPLE_NODES: &[&str] = &[
    "startEvent",
    "userTask",
    "task",
    "manualTask",
    "callActivity",
];

/// Reads the roles and elements a BPMN document refers to, without checking it.
///
/// Returns empty lists if the document is not well-formed XML. DTDs are rejected,
/// as in [`crate::parse`].
#[must_use]
pub fn references(xml: &str) -> References {
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let Ok(document) = Document::parse_with_options(xml, options) else {
        return References::default();
    };
    let mut roles = BTreeSet::new();
    let mut elements = BTreeSet::new();
    let mut data_fields = BTreeSet::new();
    // Nodes in a lane of a real role or a performer, and nodes in a lane of everyone.
    let mut assigned = HashSet::new();
    let mut open = HashSet::new();
    let mut people = Vec::new();
    for node in document.descendants() {
        if is_bpmn(node, "process") {
            data_fields.extend(fixed_fields(node));
        }
        if is_bpmn(node, "lane") {
            let owner = lane_owner(node);
            let role = match owner {
                LaneOwner::Role(key) => Some(key),
                _ => None,
            };
            roles.extend(role.map(str::to_owned));
            let refs = node
                .children()
                .filter(|child| is_bpmn(*child, "flowNodeRef"))
                .filter_map(|child| child.text())
                .map(|id| id.trim().to_owned());
            if role == Some(EVERYONE) {
                open.extend(refs);
            } else if owner != LaneOwner::None {
                assigned.extend(refs);
            }
        } else if PEOPLE_NODES.iter().any(|kind| is_bpmn(node, kind)) {
            if node.tag_name().name() != "startEvent" {
                elements.extend(flowy_attribute(node, "element").map(str::to_owned));
                data_fields.extend(task_fields(node));
            }
            people.extend(node.attribute("id").map(str::to_owned));
        }
    }
    let everyone: BTreeSet<String> = people
        .into_iter()
        .filter(|id| open.contains(id) || !assigned.contains(id))
        .collect();
    References {
        roles: roles.into_iter().collect(),
        elements: elements.into_iter().collect(),
        everyone: everyone.into_iter().collect(),
        data_fields: data_fields.into_iter().collect(),
    }
}

/// Data fields a task uses: entered or shown, and those a call task hands
/// over, on both sides (issue #72).
fn task_fields(node: XmlNode) -> Vec<String> {
    let used = task_field_keys(node).map(Some);
    let handed = ["send", "receive"].into_iter().flat_map(|name| {
        flowy_extensions(node, name)
            .flat_map(|entry| [entry.attribute("from"), entry.attribute("to")])
    });
    used.chain(handed)
        .flatten()
        .map(|field| field.trim().to_owned())
        .filter(|field| !field.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPROVAL: &str = include_str!("../tests/fixtures/approval.bpmn");

    #[test]
    fn lanes_of_roles_are_not_open_to_everyone() {
        let found = references(APPROVAL);
        assert_eq!(found.roles, ["staff", "team-leads"]);
        assert_eq!(found.everyone, Vec::<String>::new());
    }

    #[test]
    fn the_lane_of_everyone_and_nodes_outside_lanes_are_open() {
        let xml = APPROVAL.replace(r#"flowy:role="staff""#, r#"flowy:role="everyone""#);
        assert_eq!(references(&xml).everyone, ["Request", "Start"]);

        // Review is in no lane any more.
        let xml = APPROVAL.replace("<bpmn:flowNodeRef>Review</bpmn:flowNodeRef>", "");
        assert_eq!(references(&xml).everyone, ["Review"]);

        // The supervisor's lane (ADR 10) belongs to a person, not to everyone.
        let xml = APPROVAL.replace(
            r#"flowy:role="team-leads""#,
            r#"flowy:performer="creator-supervisor""#,
        );
        assert_eq!(references(&xml).everyone, Vec::<String>::new());
    }
}
