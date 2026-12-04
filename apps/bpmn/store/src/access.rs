//! Who may do what in the Store (ADR 5).
//!
//! Every signed-in user may read processes and deployed versions, because they
//! start instances from them. Only admins see drafts, model and deploy.

use flowy_runtime::{ApiError, Identity};

#[derive(Debug, Clone)]
pub struct Access {
    admin_group: String,
}

impl Access {
    pub fn new(admin_group: String) -> Self {
        Self { admin_group }
    }

    /// Whether the caller may see drafts, model and deploy.
    pub fn is_admin(&self, identity: &Identity) -> bool {
        identity.is_in_group(&self.admin_group)
    }

    /// Allows the request only for members of the admin group.
    pub fn require_admin(&self, identity: &Identity) -> Result<(), ApiError> {
        if self.is_admin(identity) {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "Only admins can see drafts, model and deploy processes.",
            ))
        }
    }
}
