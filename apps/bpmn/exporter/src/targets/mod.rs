//! Export targets as modules (ADR 25). Each one only writes a flow's
//! documentation in its own form and removes what must no longer be there; a
//! new target is a new module here and a new `kind`.

pub mod notion;

use crate::doc::FlowDoc;
use flowy_runtime::Language;

/// Why a target failed, as an admin should read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetError(pub String);

impl std::fmt::Display for TargetError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// What every target can do.
pub(crate) trait Target {
    /// The language the documentation is written in (issue #78).
    fn language(&self) -> Language;

    /// Gets ready for a round, e.g. creates the Notion database on the first.
    /// Returns the target's new state to keep, if it changed.
    async fn prepare(&mut self, refresh: bool) -> Result<Option<serde_json::Value>, TargetError>;

    /// Writes a flow, where it was before (`remote`) or anew; returns where it is now.
    async fn write(&self, doc: &FlowDoc, remote: Option<&str>) -> Result<String, TargetError>;

    /// Removes a flow that is now secret or deleted. Something already gone is fine.
    async fn remove(&self, remote: &str) -> Result<(), TargetError>;
}
