//! Call tasks (issue #62, ADR 19): a task in a lane whose person starts
//! another flow; the calling flow waits there until that instance ends.
//!
//! ```xml
//! <bpmn:callActivity id="Laptop" name="Laptop bestellen"
//!     flowy:process="…uuid…" flowy:documents="Vertrag">
//!   <bpmn:extensionElements><flowy:data field="seriennummer" /></bpmn:extensionElements>
//! </bpmn:callActivity>
//! ```
//!
//! Data fields with the same key go to the new instance; at its end, those the
//! call task enters come back. `flowy:documents` names document tasks whose
//! latest document the new instance gets as a copy.

use roxmltree::Node as XmlNode;
use uuid::Uuid;

use crate::{Automation, NodeKind, Problem, ProblemCode, ProcessModel};

/// What a call task starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Id of the flow in the Store; its latest version is started.
    pub process: Uuid,
    /// Ids of document tasks of this process whose documents go along.
    pub documents: Vec<String>,
}

/// Reads `flowy:process` and `flowy:documents`; `Err` says what is wrong.
pub(crate) fn read(element: XmlNode) -> Result<Call, String> {
    let attribute = |name: &str| {
        crate::read::flowy_attribute(element, name)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let process =
        attribute("process").ok_or("The call task needs the flow it starts (`flowy:process`).")?;
    let process = Uuid::parse_str(process)
        .map_err(|_| format!("`{process}` is no flow id (`flowy:process`)."))?;
    let documents = attribute("documents").map_or_else(Vec::new, |ids| {
        ids.split_whitespace().map(str::to_owned).collect()
    });
    Ok(Call { process, documents })
}

/// Documents must come from document tasks; nobody could choose right after
/// a call task, because the calling flow goes on by itself.
pub(crate) fn check(model: &ProcessModel, problems: &mut Vec<Problem>) {
    let documents: Vec<&str> = model
        .nodes
        .iter()
        .filter(|node| matches!(node.automation, Some(Automation::Document(_))))
        .map(|node| node.id.as_str())
        .collect();
    for node in model
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::Call)
    {
        let Some(call) = &node.call else {
            continue;
        };
        for document in call
            .documents
            .iter()
            .filter(|id| !documents.contains(&id.as_str()))
        {
            problems.push(Problem::new(
                ProblemCode::InvalidCall,
                Some(&node.id),
                format!("`{document}` is no document task of this process."),
            ));
        }
        for flow in model.outgoing(&node.id) {
            if model.node(&flow.target).is_some_and(|target| {
                target.kind == NodeKind::ExclusiveGateway && model.outgoing(&target.id).count() > 1
            }) {
                problems.push(Problem::new(
                    ProblemCode::ChoiceAfterCall,
                    Some(&node.id),
                    "A choice right after a call task has nobody to make it; put a task in between.",
                ));
            }
        }
    }
}
