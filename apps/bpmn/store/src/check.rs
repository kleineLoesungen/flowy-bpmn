//! The full check of a BPMN document before it may be deployed: the supported
//! subset (model crate) and, here, that every lane with a role refers to an
//! existing one, every task with a catalog element to an existing element and
//! every data field to one of the catalog (ADR 16).
//! Lanes of the instance creator's supervisor (ADR 10) need no role.

use flowy_bpmn_model::call::{CalledFlow, Mapping};
use flowy_bpmn_model::durations::Throughput;
use flowy_bpmn_model::fields::DataField;
use flowy_bpmn_model::{Node, Problem, ProblemCode, ProcessModel};
use uuid::Uuid;

/// Keys the document may refer to, and whether its process is locked or secret.
pub struct Known<'a> {
    pub roles: &'a [String],
    pub elements: &'a [String],
    /// The data field catalog; call tasks hand over only fields of one type (issue #72).
    pub data_fields: &'a [DataField],
    /// Keys of credentials webhooks may use (ADR 18).
    pub credentials: &'a [String],
    /// A locked or secret process must not let everyone start or work (ADR 14, issue #73).
    pub locked: bool,
    /// Flows a call task may start: not archived, with a version (ADR 19).
    pub callable: &'a [Callable],
    /// Id and key of the process checked, if known; it must not call itself.
    pub own: Option<(Uuid, &'a str)>,
}

/// A flow a call task may start, with the data fields its newest version uses.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Callable {
    pub id: Uuid,
    /// Call tasks name it by this since issue #98.
    pub key: String,
    pub fields: Vec<String>,
    /// How long its latest version takes at most; a call task takes as long (ADR 22).
    pub throughput: Option<sqlx::types::Json<Throughput>>,
}

impl Known<'_> {
    fn has_field(&self, key: &str) -> bool {
        self.data_fields.iter().any(|field| field.key == key)
    }

    fn field(&self, key: &str) -> Option<&DataField> {
        self.data_fields.iter().find(|field| field.key == key)
    }

    /// Working days a call task takes: the throughput of the flow it starts (ADR 22).
    pub fn called_days(&self, flow: &CalledFlow) -> Option<f64> {
        self.called(flow)
            .and_then(|callable| callable.throughput.as_ref())
            .map(|throughput| throughput.days)
    }

    fn called(&self, flow: &CalledFlow) -> Option<&Callable> {
        self.callable
            .iter()
            .find(|callable| flow.is(callable.id, &callable.key))
    }

    fn is_own(&self, flow: &CalledFlow) -> bool {
        self.own.is_some_and(|(id, key)| flow.is(id, key))
    }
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
            .filter(|data| !known.has_field(&data.field))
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
        .filter(|key| !known.has_field(key))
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
        let message = if known.is_own(&call.process) {
            "The call task starts this flow itself."
        } else if known.called(&call.process).is_some() {
            return None;
        } else {
            "The call task starts a flow that does not exist, is archived, secret or only documented, or has no version yet."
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
            "The process is locked or secret, but everyone may start or work here.",
        )
    });
    let mut problems: Vec<Problem> = credentials.chain(calls).chain(everyone).collect();
    for node in &model.nodes {
        problems.extend(mapping_problems(node, known));
    }
    problems
}

/// Fields a call task hands over exist, have one type on both sides, an
/// offset only where the type has one, and are used by the called flow
/// (issue #72). Unknown flows are reported elsewhere.
fn mapping_problems(node: &Node, known: &Known) -> Vec<Problem> {
    let Some(call) = &node.call else {
        return Vec::new();
    };
    let Some(called) = known.called(&call.process) else {
        return Vec::new();
    };
    let sent = call.send.iter().map(|mapping| (mapping, &mapping.to));
    let received = call.receive.iter().map(|mapping| (mapping, &mapping.from));
    sent.chain(received)
        .filter_map(|(mapping, there)| {
            mapping_problem(mapping, there, called, known)
                .map(|(code, message)| Problem::new(code, Some(&node.id), message))
        })
        .collect()
}

/// What is wrong with one pair; `there` is its key in the called flow.
fn mapping_problem(
    mapping: &Mapping,
    there: &str,
    called: &Callable,
    known: &Known,
) -> Option<(ProblemCode, String)> {
    let (Some(from), Some(to)) = (known.field(&mapping.from), known.field(&mapping.to)) else {
        let missing = if known.has_field(&mapping.from) {
            &mapping.to
        } else {
            &mapping.from
        };
        return Some((
            ProblemCode::UnknownDataField,
            format!("The call task hands over {missing:?}, which is not in the catalog."),
        ));
    };
    if from.field_type != to.field_type {
        return Some((
            ProblemCode::InvalidMapping,
            format!("{:?} and {:?} are of different types.", from.key, to.key),
        ));
    }
    if let Some(Err(message)) = mapping.offset.map(|offset| offset.fits(to.field_type)) {
        return Some((ProblemCode::InvalidMapping, message));
    }
    (!called.fields.iter().any(|field| field == there)).then(|| {
        (
            ProblemCode::InvalidMapping,
            format!("The called flow does not use {there:?}."),
        )
    })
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
// A test tells one story; splitting it would hide the steps (standards exempt tests).
#[allow(clippy::too_many_lines)]
mod tests {
    use super::*;
    use flowy_bpmn_model::fields::FieldType;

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

    fn callable(id: uuid::Uuid, fields: &[&str]) -> Callable {
        Callable {
            id,
            key: format!("flow-{}", id.as_u128()),
            fields: fields.iter().map(|&field| field.to_owned()).collect(),
            throughput: None,
        }
    }

    fn field(key: &str, field_type: FieldType) -> DataField {
        DataField {
            key: key.to_owned(),
            label: key.to_owned(),
            field_type,
            options: Vec::new(),
        }
    }

    #[test]
    fn call_tasks_hand_over_fields_that_fit() {
        let laptop = uuid::Uuid::from_u128(7);
        let call = |entries: &str| {
            APPROVAL.replace(
                r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
                &format!(
                    r#"<bpmn:callActivity id="Request" name="Fill in request" flowy:process="{laptop}">
  <bpmn:extensionElements><flowy:data field="serial" />{entries}</bpmn:extensionElements>
</bpmn:callActivity>"#
                ),
            )
        };
        let roles = ["staff".to_owned(), "team-leads".to_owned()];
        let fields = [
            field("start", FieldType::Date),
            field("ready-by", FieldType::Date),
            field("price", FieldType::Amount),
            field("serial", FieldType::Text),
            field("device", FieldType::Text),
        ];
        let called = [callable(laptop, &["ready-by", "device", "price"])];
        let known = Known {
            roles: &roles,
            elements: &[],
            data_fields: &fields,
            credentials: &[],
            locked: false,
            callable: &called,
            own: None,
        };
        let fine = call(
            r#"<flowy:send from="start" to="ready-by" offset="-7" /><flowy:receive from="device" to="serial" />"#,
        );
        assert!(check(&fine, &known).is_ok());
        for (entries, code) in [
            (
                r#"<flowy:send from="start" to="gone" />"#,
                ProblemCode::UnknownDataField,
            ),
            (
                r#"<flowy:send from="start" to="price" />"#,
                ProblemCode::InvalidMapping,
            ),
            (
                r#"<flowy:send from="start" to="ready-by" offset="0.5" />"#,
                ProblemCode::InvalidMapping,
            ),
            (
                r#"<flowy:receive from="device" to="serial" offset="1" />"#,
                ProblemCode::InvalidMapping,
            ),
            (
                r#"<flowy:send from="serial" to="device" /><flowy:send from="start" to="start" />"#,
                ProblemCode::InvalidMapping,
            ),
        ] {
            let problems = check(&call(entries), &known).unwrap_err();
            assert_eq!(
                problems
                    .iter()
                    .map(|problem| problem.code)
                    .collect::<Vec<_>>(),
                [code],
                "{entries}"
            );
        }
    }

    #[test]
    fn call_tasks_start_flows_that_can_run() {
        let laptop = uuid::Uuid::from_u128(7);
        let own = uuid::Uuid::from_u128(8);
        // By Store id as before, or by key (issue #98).
        let call = |target: &str| {
            let attribute = if uuid::Uuid::parse_str(target).is_ok() {
                "flowy:process"
            } else {
                "calledElement"
            };
            APPROVAL.replace(
                r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
                &format!(r#"<bpmn:callActivity id="Request" name="Fill in request" {attribute}="{target}" />"#),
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
            own: Some((own, "flow-8")),
        };
        let both = [callable(laptop, &[]), callable(own, &[])];
        for target in [laptop.to_string(), "flow-7".to_owned()] {
            assert!(check(&call(&target), &known(&both)).is_ok(), "{target}");
        }
        for (target, callable) in [
            (laptop.to_string(), &[][..]),
            ("flow-7".to_owned(), &[][..]),
            ("flow-9".to_owned(), &both[..]),
            (own.to_string(), &both[..]),
            // The draft of a flow without a version calls itself by key.
            ("flow-8".to_owned(), &both[..1]),
        ] {
            let problems = check(&call(&target), &known(callable)).unwrap_err();
            assert_eq!(problems.len(), 1, "{target}");
            assert_eq!(problems[0].code, ProblemCode::UnknownCalledFlow);
        }
    }
}
