//! Call tasks (issue #62, ADR 19): a task in a lane whose person starts
//! another flow; the calling flow waits there until that instance ends.
//!
//! ```xml
//! <bpmn:callActivity id="Laptop" name="Laptop bestellen"
//!     flowy:process="…uuid…" flowy:documents="Vertrag">
//!   <bpmn:extensionElements>
//!     <flowy:data field="seriennummer" />
//!     <flowy:send from="beginn-am" to="bereitstellen-bis" offset="-7" />
//!     <flowy:receive from="geraet" to="seriennummer" />
//!   </bpmn:extensionElements>
//! </bpmn:callActivity>
//! ```
//!
//! Data fields with the same key go to the new instance; at its end, those the
//! call task enters come back. `flowy:send` and `flowy:receive` add other
//! pairs, moved by an offset if given (issue #72); a pair wins over the same
//! key. `flowy:documents` names document tasks whose latest document the new
//! instance gets as a copy.

use roxmltree::Node as XmlNode;
use uuid::Uuid;

use std::collections::HashMap;

use serde_json::Value;

use crate::fields::{DataField, Offset, check_value};
use crate::{DataUse, NodeKind, Problem, ProblemCode, ProcessModel};

/// What a call task starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Id of the flow in the Store; its latest version is started.
    pub process: Uuid,
    /// Ids of document tasks of this process whose documents go along.
    pub documents: Vec<String>,
    /// Fields of this flow that go to other fields of the new instance.
    pub send: Vec<Mapping>,
    /// Fields of the new instance that come back into fields of this flow.
    pub receive: Vec<Mapping>,
}

/// One data field handed over to a field with another key (issue #72).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    /// Key in the flow the value comes from.
    pub from: String,
    /// Key in the flow the value goes to; both fields have the same type.
    pub to: String,
    /// Moves dates by days, numbers and amounts by a value.
    pub offset: Option<Offset>,
}

/// The values one flow hands over to another (issue #72): of the `fields`
/// there, those with the same key here, then the `mappings`, moved by their
/// offset. A pair wins over the same key; what does not fit is left out.
#[must_use]
pub fn hand_over<S: std::hash::BuildHasher>(
    values: &HashMap<String, Value, S>,
    fields: &[DataField],
    mappings: &[Mapping],
) -> Vec<(String, Value)> {
    let mut handed: Vec<(String, Value)> = fields
        .iter()
        .filter(|field| !mappings.iter().any(|mapping| mapping.to == field.key))
        .filter_map(|field| Some((field.key.clone(), values.get(&field.key)?.clone())))
        .collect();
    for mapping in mappings {
        let Some(field) = fields.iter().find(|field| field.key == mapping.to) else {
            continue;
        };
        let Some(value) = values.get(&mapping.from) else {
            continue;
        };
        let moved = match mapping.offset {
            Some(offset) => offset.apply(field.field_type, value),
            None => Ok(value.clone()),
        };
        if let Ok(Some(value)) = moved.and_then(|value| check_value(field, &value)) {
            handed.push((field.key.clone(), value));
        }
    }
    handed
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
    Ok(Call {
        process,
        documents,
        send: mappings(element, "send")?,
        receive: mappings(element, "receive")?,
    })
}

/// The `flowy:send` or `flowy:receive` entries of a call task.
fn mappings(element: XmlNode, name: &str) -> Result<Vec<Mapping>, String> {
    crate::read::flowy_extensions(element, name)
        .map(|entry| {
            let attribute = |attribute: &str| {
                entry
                    .attribute(attribute)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
            };
            let (Some(from), Some(to)) = (attribute("from"), attribute("to")) else {
                return Err(format!("`flowy:{name}` needs `from` and `to`."));
            };
            let offset = match attribute("offset") {
                None => None,
                Some(text) => Some(Offset::parse(text).ok_or_else(|| {
                    format!("`{text}` is no offset; use a number with at most two decimals.")
                })?),
            };
            Ok(Mapping {
                from: from.to_owned(),
                to: to.to_owned(),
                offset,
            })
        })
        .collect()
}

/// Documents must come from document tasks; nobody could choose right after
/// a call task, because the calling flow goes on by itself.
pub(crate) fn check(model: &ProcessModel, problems: &mut Vec<Problem>) {
    let documents = crate::automation::document_tasks(model);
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
        mapping_problems(node, call, problems);
        if crate::automation::choice_right_after(model, &node.id) {
            problems.push(Problem::new(
                ProblemCode::ChoiceAfterCall,
                Some(&node.id),
                "A choice right after a call task has nobody to make it; put a task in between.",
            ));
        }
    }
}

/// What comes back goes only into fields the call task enters, and no field
/// gets two values.
fn mapping_problems(node: &crate::Node, call: &Call, problems: &mut Vec<Problem>) {
    let entered: Vec<&str> = node
        .data
        .iter()
        .filter(|data| data.data_use == DataUse::Enter)
        .map(|data| data.field.as_str())
        .collect();
    for mapping in call
        .receive
        .iter()
        .filter(|mapping| !entered.contains(&mapping.to.as_str()))
    {
        problems.push(Problem::new(
            ProblemCode::InvalidMapping,
            Some(&node.id),
            format!(
                "`{}` comes back only if the call task enters it.",
                mapping.to
            ),
        ));
    }
    for mappings in [&call.send, &call.receive] {
        for (index, mapping) in mappings.iter().enumerate() {
            if mappings[..index].iter().any(|other| other.to == mapping.to) {
                problems.push(Problem::new(
                    ProblemCode::InvalidMapping,
                    Some(&node.id),
                    format!("`{}` gets two values.", mapping.to),
                ));
            }
        }
    }
}
