//! The full check of a BPMN document before it may be deployed: the supported
//! subset (model crate) and, here, that every lane with a role refers to an
//! existing one, every task with a catalog element to an existing element and
//! every data field to one of the catalog (ADR 16).
//! Lanes of the instance creator's supervisor (ADR 10) need no role.

use flowy_bpmn_model::{Problem, ProblemCode, ProcessModel};

/// Keys the document may refer to, and whether its process is locked.
pub struct Known<'a> {
    pub roles: &'a [String],
    pub elements: &'a [String],
    pub data_fields: &'a [String],
    /// Keys of credentials webhooks may use (ADR 18).
    pub credentials: &'a [String],
    /// A locked process must not let everyone start or work (ADR 14).
    pub locked: bool,
    /// Flows a call task may start: not archived, with a version (ADR 19).
    pub callable: &'a [uuid::Uuid],
    /// The process checked, if known; it must not call itself.
    pub own: Option<uuid::Uuid>,
}

/// Parses and checks `xml` against the existing roles and catalog elements.
pub fn check(xml: &str, known: &Known) -> Result<ProcessModel, Vec<Problem>> {
    let model = flowy_bpmn_model::parse(xml)?;
    let mut problems = catalog_problems(&model, known);
    problems.extend(reference_problems(xml, &model, known));
    if problems.is_empty() {
        Ok(model)
    } else {
        Err(problems)
    }
}

/// Roles, elements and data fields the process uses that do not exist.
fn catalog_problems(model: &ProcessModel, known: &Known) -> Vec<Problem> {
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
    let data = model.nodes.iter().flat_map(|node| {
        node.data
            .iter()
            .filter(|data| !known.data_fields.contains(&data.field))
            .map(|data| {
                Problem::new(
                    ProblemCode::UnknownDataField,
                    Some(&node.id),
                    format!(
                        "The task uses the data field {:?}, which is not in the catalog.",
                        data.field
                    ),
                )
            })
    });
    let fixed = model
        .fixed
        .iter()
        .filter(|key| !known.data_fields.contains(key))
        .map(|key| {
            Problem::new(
                ProblemCode::UnknownDataField,
                None,
                format!("The process fixes the data field {key:?}, which is not in the catalog."),
            )
        });
    lanes.chain(tasks).chain(data).chain(fixed).collect()
}

/// Credentials and called flows that do not exist, and the lane of
/// "everyone" in a locked process.
fn reference_problems(xml: &str, model: &ProcessModel, known: &Known) -> Vec<Problem> {
    let credentials = model.nodes.iter().filter_map(|node| {
        let Some(flowy_bpmn_model::Automation::Webhook(hook)) = &node.automation else {
            return None;
        };
        let key = hook.credential.as_deref()?;
        (!known.credentials.iter().any(|known| known == key)).then(|| {
            Problem::new(
                ProblemCode::UnknownCredential,
                Some(&node.id),
                format!("The webhook uses the credential {key:?}, which does not exist."),
            )
        })
    });
    let calls = model.nodes.iter().filter_map(|node| {
        let call = node.call.as_ref()?;
        let message = if Some(call.process) == known.own {
            "The call task starts this flow itself."
        } else if known.callable.contains(&call.process) {
            return None;
        } else {
            "The call task starts a flow that does not exist, is archived or has no version yet."
        };
        Some(Problem::new(
            ProblemCode::UnknownCalledFlow,
            Some(&node.id),
            message,
        ))
    });
    let open = if known.locked {
        flowy_bpmn_model::references(xml).everyone
    } else {
        Vec::new()
    };
    let everyone = open.iter().map(|id| {
        Problem::new(
            ProblemCode::EveryoneInLockedProcess,
            Some(id),
            "The process is locked, but everyone may start or work here.",
        )
    });
    credentials.chain(calls).chain(everyone).collect()
}

/// Hints that never block a deploy: tasks that use deleted elements or data
/// fields (issue #66). They keep working, but should be replaced.
pub fn hints(xml: &str, deleted_elements: &[String], deleted_fields: &[String]) -> Vec<Problem> {
    let Ok(model) = flowy_bpmn_model::parse(xml) else {
        return Vec::new();
    };
    let mut hints = Vec::new();
    for node in &model.nodes {
        if let Some(element) = node.element.as_deref()
            && deleted_elements.iter().any(|key| key == element)
        {
            hints.push(Problem::new(
                ProblemCode::DeletedElement,
                Some(&node.id),
                format!("The element {element:?} is deleted; replace it."),
            ));
        }
        for data in node
            .data
            .iter()
            .filter(|data| deleted_fields.contains(&data.field))
        {
            hints.push(Problem::new(
                ProblemCode::DeletedDataField,
                Some(&node.id),
                format!("The data field {:?} is deleted; replace it.", data.field),
            ));
        }
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPROVAL: &str = include_str!("../../model/tests/fixtures/approval.bpmn");

    fn with_roles(roles: &[String]) -> Known<'_> {
        Known {
            roles,
            elements: &[],
            data_fields: &[],
            credentials: &[],
            locked: false,
            callable: &[],
            own: None,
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
            data_fields: &[],
            credentials: &[],
            locked: false,
            callable: &[],
            own: None,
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

    #[test]
    fn a_locked_process_keeps_everyone_out() {
        let xml = APPROVAL.replace(r#"flowy:role="staff""#, r#"flowy:role="everyone""#);
        let roles = ["everyone".to_owned(), "team-leads".to_owned()];
        assert!(check(&xml, &with_roles(&roles)).is_ok());
        let locked = Known {
            roles: &roles,
            elements: &[],
            data_fields: &[],
            credentials: &[],
            locked: true,
            callable: &[],
            own: None,
        };
        let problems = check(&xml, &locked).unwrap_err();
        let ids: Vec<_> = problems
            .iter()
            .map(|problem| problem.element_id.as_deref())
            .collect();
        assert_eq!(ids, [Some("Request"), Some("Start")]);
        assert!(
            problems
                .iter()
                .all(|problem| problem.code == ProblemCode::EveryoneInLockedProcess)
        );
    }

    #[test]
    fn call_tasks_start_flows_that_can_run() {
        let laptop = uuid::Uuid::from_u128(7);
        let own = uuid::Uuid::from_u128(8);
        let call = |target: uuid::Uuid| {
            APPROVAL.replace(
                r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
                &format!(r#"<bpmn:callActivity id="Request" name="Fill in request" flowy:process="{target}" />"#),
            )
        };
        let roles = ["staff".to_owned(), "team-leads".to_owned()];
        let known = |callable| Known {
            roles: &roles,
            elements: &[],
            data_fields: &[],
            credentials: &[],
            locked: false,
            callable,
            own: Some(own),
        };
        let both = [laptop, own];
        assert!(check(&call(laptop), &known(&both)).is_ok());
        for (target, callable) in [(laptop, &[][..]), (own, &both[..])] {
            let problems = check(&call(target), &known(callable)).unwrap_err();
            assert_eq!(problems.len(), 1);
            assert_eq!(problems[0].code, ProblemCode::UnknownCalledFlow);
        }
    }
}
