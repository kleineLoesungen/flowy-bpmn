//! Who may do what in the Store (ADR 5, ADR 8, issue #17).
//!
//! - Every signed-in user reads processes and deployed versions.
//! - Members of the process's owner role and admins see the draft, model,
//!   deploy, rename, hand over and delete. Archived processes stay read-only.
//! - Creating needs a role to own the process: your own, or any for admins.
//! - Visibility (ADR 14, issue #73): public processes everyone sees. Locked
//!   and secret ones are seen in full only by admins, the owner role, the
//!   roles of their lanes (draft and latest version) and whoever takes part
//!   through instances. Of a locked process everyone else sees the title, so
//!   other flows can call it; a secret one does not exist for them.

use flowy_runtime::{ApiError, EVERYONE_ROLE, Identity};

use serde::{Deserialize, Serialize};

use crate::db::ProcessRow;

/// Who sees a process (ADR 14, issue #73).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    /// Everyone sees all of it.
    #[default]
    Public,
    /// Everyone sees the title; other flows may call it.
    Locked,
    /// Only those involved see it; no flow may call it.
    Secret,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Locked => "locked",
            Self::Secret => "secret",
        }
    }

    /// The stored name; the Store writes only valid ones.
    pub fn from_db(name: &str) -> Self {
        match name {
            "locked" => Self::Locked,
            "secret" => Self::Secret,
            _ => Self::Public,
        }
    }

    /// Not public: nothing may be open to everyone.
    pub fn is_closed(self) -> bool {
        self != Self::Public
    }
}

/// How much of a process a caller sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
    All,
    /// Only the title of a locked process.
    Title,
    Nothing,
}

/// Whether the caller may change the process (draft, deploy, owner, delete).
pub fn can_edit(caller: &Identity, process: &ProcessRow) -> bool {
    process.archived_at.is_none()
        && (caller.is_admin
            || process
                .owner_role
                .as_deref()
                .is_some_and(|role| caller.has_role(role)))
}

/// Allows changing the process only for members of its owner role and admins.
pub fn require_edit(caller: &Identity, process: &ProcessRow) -> Result<(), ApiError> {
    if process.archived_at.is_some() {
        return Err(ApiError::conflict(
            "process_archived",
            "The process is archived and can no longer be changed.",
        ));
    }
    if can_edit(caller, process) {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "Only members of the role that owns the process and admins can change it.",
        ))
    }
}

/// Whether the caller sees all of a process without asking the engine: admins,
/// the owner role and the roles of its lanes. Public processes everyone sees.
pub fn sees_without_instances(caller: &Identity, process: &ProcessRow) -> bool {
    !process.visibility().is_closed()
        || caller.is_admin
        || process
            .owner_role
            .as_deref()
            .is_some_and(|role| caller.has_role(role))
        || process
            .draft_roles
            .iter()
            .chain(&process.version_roles)
            .any(|role| role != EVERYONE_ROLE && caller.has_role(role))
}

/// What the caller sees of a process, given whether they take part in one of
/// its instances.
pub fn sight(caller: &Identity, process: &ProcessRow, involved: bool) -> Sight {
    if involved || sees_without_instances(caller, process) {
        Sight::All
    } else if process.visibility() == Visibility::Locked {
        Sight::Title
    } else {
        Sight::Nothing
    }
}

/// Whether the caller has any role besides `everyone`, which is needed to own processes.
pub fn has_own_role(caller: &Identity) -> bool {
    caller.roles.iter().any(|role| role != EVERYONE_ROLE)
}

/// Checks that the caller may give a process to `role`.
///
/// Users may pick one of their own roles; admins any existing role
/// (`known_roles`). `everyone` can never own a process.
pub fn require_may_own(
    caller: &Identity,
    role: &str,
    known_roles: &[String],
) -> Result<(), ApiError> {
    if role == EVERYONE_ROLE {
        return Err(ApiError::unprocessable(
            "invalid_owner_role",
            "A process must belong to a role other than \"everyone\".",
        ));
    }
    if caller.is_admin {
        if known_roles.iter().any(|known| known == role) {
            return Ok(());
        }
        return Err(ApiError::unprocessable(
            "unknown_role",
            format!("There is no role {role:?}."),
        ));
    }
    if caller.has_role(role) {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "You can only give a process to a role you have.",
        ))
    }
}
