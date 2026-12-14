//! The standard BPMN forms of data fields and roles (issues #93, #97, ADR 21).
//! Where BPMN has a place for something, that place carries the meaning, so a
//! file says the same in other tools:
//!
//! ```xml
//! <bpmn:definitions xmlns:xsd="http://www.w3.org/2001/XMLSchema" …>
//!   <bpmn:itemDefinition id="Item_betrag" structureRef="xsd:decimal" />
//!   <bpmn:resource id="Role_staff" name="Mitarbeitende" />
//!   <bpmn:process id="urlaub">
//!     <bpmn:dataObject id="Field_betrag" name="Betrag" itemSubjectRef="Item_betrag" />
//!     <bpmn:laneSet><bpmn:lane id="L" partitionElementRef="Role_staff">…</bpmn:lane></bpmn:laneSet>
//!     <bpmn:userTask id="Antrag">
//!       <bpmn:ioSpecification>
//!         <bpmn:dataInput id="Antrag_show_beginn" />
//!         <bpmn:dataOutput id="Antrag_enter_betrag" />
//!         <bpmn:inputSet><bpmn:dataInputRefs>Antrag_show_beginn</bpmn:dataInputRefs></bpmn:inputSet>
//!         <bpmn:outputSet>
//!           <bpmn:dataOutputRefs>Antrag_enter_betrag</bpmn:dataOutputRefs>
//!           <!-- an optional output is a field that need not be filled in -->
//!         </bpmn:outputSet>
//!       </bpmn:ioSpecification>
//!       <bpmn:dataInputAssociation><bpmn:sourceRef>Field_beginn</bpmn:sourceRef>…
//!       <bpmn:dataOutputAssociation>…<bpmn:targetRef>Field_betrag</bpmn:targetRef>…
//!       <bpmn:potentialOwner><bpmn:resourceRef>Role_staff</bpmn:resourceRef></bpmn:potentialOwner>
//!     </bpmn:userTask>
//! ```
//!
//! The id of a data object is `Field_` and the field's key, of a resource
//! `Role_` and the role's key, or `Performer_` and a performer
//! (`creator-supervisor`, ADR 10); the lane decides who works on a task, the
//! potential owners only repeat it for other tools. Documents written before
//! use `flowy:data`, `flowy:role` and `flowy:performer`, read as well.

use roxmltree::Node as XmlNode;

use crate::read::{flowy_attribute, flowy_extensions, is_bpmn};
use crate::{DataRef, DataUse};

/// Start of the id of the data object of a field.
pub const FIELD_PREFIX: &str = "Field_";
/// Start of the id of the resource of a role.
pub const ROLE_PREFIX: &str = "Role_";
/// Start of the id of the resource of a performer.
pub const PERFORMER_PREFIX: &str = "Performer_";

/// What a lane names: a role, a performer, or neither, as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaneOwner<'a> {
    Role(&'a str),
    Performer(&'a str),
    None,
}

/// The role or performer of a lane: its `partitionElementRef`, else
/// `flowy:role` or `flowy:performer` of drafts from before. Both forms at once
/// are reported by the reader.
pub(crate) fn lane_owners<'a>(lane: XmlNode<'a, '_>) -> (LaneOwner<'a>, LaneOwner<'a>) {
    let standard = match lane.attribute("partitionElementRef").map(local_name) {
        Some(reference) => {
            let key = |prefix| {
                reference
                    .strip_prefix(prefix)
                    .filter(|key: &&str| !key.is_empty())
            };
            if let Some(key) = key(ROLE_PREFIX) {
                LaneOwner::Role(key)
            } else if let Some(key) = key(PERFORMER_PREFIX) {
                LaneOwner::Performer(key)
            } else {
                LaneOwner::None
            }
        }
        None => LaneOwner::None,
    };
    let older = match (
        flowy_attribute(lane, "role")
            .map(str::trim)
            .filter(|key| !key.is_empty()),
        flowy_attribute(lane, "performer")
            .map(str::trim)
            .filter(|key| !key.is_empty()),
    ) {
        (Some(role), _) => LaneOwner::Role(role),
        (None, Some(performer)) => LaneOwner::Performer(performer),
        (None, None) => LaneOwner::None,
    };
    (standard, older)
}

/// What a lane names, the standard form first.
pub(crate) fn lane_owner<'a>(lane: XmlNode<'a, '_>) -> LaneOwner<'a> {
    match lane_owners(lane) {
        (LaneOwner::None, older) => older,
        (standard, _) => standard,
    }
}

/// One data field of a task as written, before it is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WrittenData<'a> {
    /// `None` if the entry names no field.
    pub field: Option<&'a str>,
    /// `None` if `flowy:data` has an unknown `use`.
    pub data_use: Option<DataUse>,
    pub required: bool,
}

/// The data fields of a task: from its data associations to data objects of
/// fields, else from `flowy:data`. Fields it shows come first, then those it
/// enters, as BPMN orders inputs before outputs.
pub(crate) fn task_data<'a>(task: XmlNode<'a, '_>) -> Vec<WrittenData<'a>> {
    let standard = standard_data(task);
    if !standard.is_empty() {
        return standard;
    }
    flowy_extensions(task, "data")
        .map(|entry| {
            let data_use = match entry.attribute("use").map(str::trim) {
                None | Some("enter") => Some(DataUse::Enter),
                Some("show") => Some(DataUse::Show),
                Some(_) => None,
            };
            WrittenData {
                field: entry
                    .attribute("field")
                    .map(str::trim)
                    .filter(|field| !field.is_empty()),
                data_use,
                required: data_use == Some(DataUse::Enter)
                    && entry.attribute("required") == Some("true"),
            }
        })
        .collect()
}

fn standard_data<'a>(task: XmlNode<'a, '_>) -> Vec<WrittenData<'a>> {
    let optional = optional_outputs(task);
    let mut data = Vec::new();
    for association in task.children().filter(XmlNode::is_element) {
        let (data_use, object, port) = if is_bpmn(association, "dataInputAssociation") {
            (
                DataUse::Show,
                reference(association, "sourceRef"),
                reference(association, "targetRef"),
            )
        } else if is_bpmn(association, "dataOutputAssociation") {
            (
                DataUse::Enter,
                reference(association, "targetRef"),
                reference(association, "sourceRef"),
            )
        } else {
            continue;
        };
        let Some(key) = object.and_then(|object| object.strip_prefix(FIELD_PREFIX)) else {
            continue;
        };
        data.push(WrittenData {
            field: Some(key),
            data_use: Some(data_use),
            required: data_use == DataUse::Enter
                && port.is_some_and(|port| !optional.contains(&port)),
        });
    }
    data
}

/// Ids of the outputs a task may leave empty (`optionalOutputRefs`).
fn optional_outputs<'a>(task: XmlNode<'a, '_>) -> Vec<&'a str> {
    task.children()
        .filter(|child| is_bpmn(*child, "ioSpecification"))
        .flat_map(|specification| specification.children())
        .filter(|child| is_bpmn(*child, "outputSet"))
        .flat_map(|set| set.children())
        .filter(|child| is_bpmn(*child, "optionalOutputRefs"))
        .filter_map(|child| child.text())
        .map(str::trim)
        .collect()
}

/// The text of the first child `name` of an association, a reference by id;
/// a `sourceRef` may appear more than once, the first one counts.
fn reference<'a>(association: XmlNode<'a, '_>, name: &str) -> Option<&'a str> {
    association
        .children()
        .find(|child| is_bpmn(*child, name))
        .and_then(|child| child.text())
        .map(str::trim)
        .filter(|id| !id.is_empty())
}

/// A reference may be a qualified name; the part after the prefix counts.
fn local_name(reference: &str) -> &str {
    reference.rsplit(':').next().unwrap_or(reference).trim()
}

/// The data fields of a task with a known use, for what a document refers to.
pub(crate) fn task_field_keys<'a>(task: XmlNode<'a, '_>) -> impl Iterator<Item = &'a str> {
    task_data(task).into_iter().filter_map(|data| data.field)
}

impl WrittenData<'_> {
    /// The checked entry, or `None` if it names no field or no known use.
    pub(crate) fn data_ref(&self) -> Option<DataRef> {
        Some(DataRef {
            field: self.field?.to_owned(),
            data_use: self.data_use?,
            required: self.required,
        })
    }
}
