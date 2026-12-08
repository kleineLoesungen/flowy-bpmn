//! The full check of a BPMN document before it may be deployed: the supported
//! subset (model crate) and, here, that every lane refers to an existing role.

use flowy_bpmn_model::{Problem, ProblemCode, ProcessModel};

/// Parses and checks `xml`; `known_roles` are the keys of all existing roles.
pub fn check(xml: &str, known_roles: &[String]) -> Result<ProcessModel, Vec<Problem>> {
    let model = flowy_bpmn_model::parse(xml)?;
    let problems: Vec<Problem> = model
        .lanes
        .iter()
        .filter_map(|lane| {
            let role = lane.role.as_deref()?;
            (!known_roles.iter().any(|known| known == role)).then(|| {
                Problem::new(
                    ProblemCode::UnknownRole,
                    Some(&lane.id),
                    format!("The lane refers to the role {role:?}, which does not exist."),
                )
            })
        })
        .collect();
    if problems.is_empty() {
        Ok(model)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPROVAL: &str = include_str!("../../model/tests/fixtures/approval.bpmn");

    #[test]
    fn accepts_lanes_with_known_roles() {
        let known = [
            "everyone".to_owned(),
            "staff".to_owned(),
            "team-leads".to_owned(),
        ];
        assert!(check(APPROVAL, &known).is_ok());
    }

    #[test]
    fn reports_lanes_with_unknown_roles() {
        let known = ["everyone".to_owned(), "staff".to_owned()];
        let problems = check(APPROVAL, &known).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].code, ProblemCode::UnknownRole);
        assert_eq!(problems[0].element_id.as_deref(), Some("Lane_Lead"));
    }
}
