//! Who may do what in the Store (ADR 5, ADR 8).
//!
//! Every signed-in user may read processes and deployed versions, because they
//! start instances from them. Only admins see drafts, model and deploy. Whether
//! the caller is an admin comes from the gateway (`X-User-Admin`).

use flowy_runtime::{ApiError, Identity};

/// Allows the request only for admins.
pub fn require_admin(identity: &Identity) -> Result<(), ApiError> {
    if identity.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "Only admins can see drafts, model and deploy processes.",
        ))
    }
}
