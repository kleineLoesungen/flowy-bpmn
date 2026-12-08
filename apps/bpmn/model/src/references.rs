//! What a document refers to, read leniently so that unfinished drafts count
//! too: the roles of its lanes and the catalog elements of its tasks. The Store
//! uses this to filter and search processes.

use std::collections::BTreeSet;

use roxmltree::{Document, ParsingOptions};

use crate::read::{flowy_attribute, is_bpmn};

/// Keys a document refers to, each sorted and without duplicates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct References {
    /// Roles of lanes (`flowy:role`).
    pub roles: Vec<String>,
    /// Catalog elements of tasks (`flowy:element`).
    pub elements: Vec<String>,
}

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
    for node in document.descendants() {
        if is_bpmn(node, "lane") {
            roles.extend(flowy_attribute(node, "role").map(str::to_owned));
        } else if ["userTask", "task", "manualTask"]
            .iter()
            .any(|kind| is_bpmn(node, kind))
        {
            elements.extend(flowy_attribute(node, "element").map(str::to_owned));
        }
    }
    References {
        roles: roles.into_iter().collect(),
        elements: elements.into_iter().collect(),
    }
}
