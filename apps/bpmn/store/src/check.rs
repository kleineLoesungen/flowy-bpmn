//! The full check of a BPMN document before it may be deployed: the supported
//! subset (model crate) and, here, that every lane with a role refers to an
//! existing one and every task with a catalog element to an existing element.
//! Lanes of the instance creator's supervisor (ADR 10) need no role.

use flowy_bpmn_model::{Problem, ProblemCode, ProcessModel};

/// Keys the document may refer to.
pub struct Known<'a> {
    pub roles: &'a [String],
    pub elements: &'a [String],
}

/// Parses and checks `xml` against the existing roles and catalog elements.
pub fn check(xml: &str, known: &Known) -> Result<ProcessModel, Vec<Problem>> {
    let model = flowy_bpmn_model::parse(xml)?;
    let lanes = model.lanes.iter().filter_map(|lane| {
        let role = lane.role.as_deref()?;
        (!known.roles.iter().any(|key| key == role)).then(|| {
            Problem::new(
                ProblemCode::UnknownRole,
                Some(&lane.id),
                format!("The lane refers to the role {role:?}, which does not exist."),
            )
        })
    });
    let tasks = model.nodes.iter().filter_map(|node| {
        let element = node.element.as_deref()?;
        (!known.elements.iter().any(|key| key == element)).then(|| {
            Problem::new(
                ProblemCode::UnknownElement,
                Some(&node.id),
                format!("The task refers to the element {element:?}, which is not in the catalog."),
            )
        })
    });
    let problems: Vec<Problem> = lanes.chain(tasks).collect();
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

    fn with_roles(roles: &[String]) -> Known<'_> {
        Known {
            roles,
            elements: &[],
        }
    }

    #[test]
    fn reports_tasks_with_unknown_elements() {
        let xml = APPROVAL.replace(
            r#"<bpmn:userTask id="Review""#,
            r#"<bpmn:userTask flowy:element="review" id="Review""#,
        );
        let roles = ["staff".to_owned(), "team-leads".to_owned()];
        let problems = check(&xml, &with_roles(&roles)).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].code, ProblemCode::UnknownElement);
        assert_eq!(problems[0].element_id.as_deref(), Some("Review"));

        let elements = ["review".to_owned()];
        let known = Known {
            roles: &roles,
            elements: &elements,
        };
        let model = check(&xml, &known).unwrap();
        assert_eq!(
            model.node("Review").unwrap().element.as_deref(),
            Some("review")
        );
    }

    #[test]
    fn accepts_lanes_with_known_roles() {
        let known = [
            "everyone".to_owned(),
            "staff".to_owned(),
            "team-leads".to_owned(),
        ];
        assert!(check(APPROVAL, &with_roles(&known)).is_ok());
    }

    #[test]
    fn reports_lanes_with_unknown_roles() {
        let known = ["everyone".to_owned(), "staff".to_owned()];
        let problems = check(APPROVAL, &with_roles(&known)).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].code, ProblemCode::UnknownRole);
        assert_eq!(problems[0].element_id.as_deref(), Some("Lane_Lead"));
    }

    #[test]
    fn accepts_the_lane_of_the_creator_supervisor() {
        let xml = APPROVAL.replace(
            r#"flowy:role="team-leads""#,
            r#"flowy:performer="creator-supervisor""#,
        );
        let known = ["everyone".to_owned(), "staff".to_owned()];
        let model =
            check(&xml, &with_roles(&known)).expect("no role needed for the supervisor lane");
        assert!(model.lanes.iter().any(|lane| lane.performer.is_some()));
    }
}
