//! Conflicts admins must know about (issue #73): a deployed flow whose call
//! task starts a flow that can no longer be called. Admins need not take part
//! in a flow to be told; only they see everything.

use flowy_bpmn_model::NodeKind;
use serde::Serialize;
use uuid::Uuid;

use crate::access::Visibility;
use crate::db::ProcessRow;

/// One call task that goes nowhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub process_id: Uuid,
    pub process_name: String,
    /// The call task in the latest version.
    pub task_id: String,
    pub task_name: Option<String>,
    /// The called flow's id; `None` if it does not exist.
    pub called_id: Option<Uuid>,
    /// Its key or id as the call task names it (issue #98).
    pub called: String,
    /// `None` if the called flow does not exist any more.
    pub called_name: Option<String>,
    /// `secret`, `archived`, `documentation` (only documented, issue #153) or `missing`.
    pub reason: &'static str,
}

/// The conflicts in `latest`, the latest versions (process id and XML) of the
/// flows that are not archived; `processes` are all flows, archived included.
pub fn conflicts(latest: &[(Uuid, String)], processes: &[ProcessRow]) -> Vec<Conflict> {
    let mut found = Vec::new();
    for (id, xml) in latest {
        let (Some(process), Ok(model)) = (
            processes.iter().find(|process| process.id == *id),
            flowy_bpmn_model::parse(xml),
        ) else {
            continue;
        };
        for node in model
            .nodes
            .iter()
            .filter(|node| node.kind == NodeKind::Call)
        {
            let Some(call) = &node.call else {
                continue;
            };
            let called = processes
                .iter()
                .find(|process| call.process.is(process.id, &process.key));
            let reason = match called {
                None => "missing",
                Some(called) if called.archived_at.is_some() => "archived",
                Some(called) if called.visibility() == Visibility::Secret => "secret",
                Some(called) if called.documentation_only => "documentation",
                Some(_) => continue,
            };
            found.push(Conflict {
                process_id: process.id,
                process_name: process.name.clone(),
                task_id: node.id.clone(),
                task_name: node.name.clone(),
                called_id: called.map(|called| called.id),
                called: call.process.to_string(),
                called_name: called.map(|called| called.name.clone()),
                reason,
            });
        }
    }
    found
}
