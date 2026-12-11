//! Who may do what in the Store (ADR 5, ADR 8, issue #17).
//!
//! - Every signed-in user reads processes and deployed versions.
//! - Members of the process's owner role and admins see the draft, model,
//!   deploy, rename, hand over and delete. Archived processes stay read-only.
//! - Creating needs a role to own the process: your own, or any for admins.
//! - Locked processes (ADR 14) are visible only to admins, the owner role, the
//!   roles of their lanes (draft and latest version) and whoever takes part
//!   through instances; everyone else is told they do not exist.

use flowy_runtime::{ApiError, EVERYONE_ROLE, Identity};

use crate::db::ProcessRow;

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

/// Whether the caller sees a locked process without asking the engine: admins,
/// the owner role and the roles of its lanes. Unlocked processes everyone sees.
pub fn sees_without_instances(caller: &Identity, process: &ProcessRow) -> bool {
    !process.locked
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
