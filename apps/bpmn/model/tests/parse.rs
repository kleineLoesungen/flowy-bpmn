// Durations are rounded to a hundredth, so comparing them exactly is meant.
#![allow(clippy::float_cmp)]
// A test tells one story; splitting it would hide the steps (standards exempt tests).
#![allow(clippy::too_many_lines)]

use flowy_bpmn_model::call::CalledFlow;
use flowy_bpmn_model::durations::DEFAULT_DAY_MINUTES;
use flowy_bpmn_model::fields::Offset;
use flowy_bpmn_model::process_key::{
    process_key, with_calls_renamed, with_flow_identity, with_process_id, with_process_id_and_name,
    without_hidden_calls,
};
use flowy_bpmn_model::{
    DataRef, DataUse, NodeKind, Performer, ProblemCode, References, parse, references,
};

const APPROVAL: &str = include_str!("fixtures/approval.bpmn");

/// Wraps process content into a BPMN document.
fn process(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:flowy="urn:flowy:bpmn:1" id="D" targetNamespace="t">
  <bpmn:process id="P">{body}</bpmn:process>
</bpmn:definitions>"#
    )
}

/// Start → task → end, plus `extra` elements.
fn simple_with(extra: &str) -> String {
    process(&format!(
        r#"<bpmn:startEvent id="S" />
<bpmn:userTask id="T" name="Do it" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="T" />
<bpmn:sequenceFlow id="F2" sourceRef="T" targetRef="E" />
{extra}"#
    ))
}

fn codes(xml: &str) -> Vec<ProblemCode> {
    parse(xml)
        .expect_err("the model should be rejected")
        .into_iter()
        .map(|problem| problem.code)
        .collect()
}

#[test]
fn the_start_lane_decides_who_may_start() {
    assert_eq!(parse(APPROVAL).unwrap().start_role(), "staff");
    // Without a lane anyone may start (ADR 9).
    assert_eq!(parse(&simple_with("")).unwrap().start_role(), "everyone");
}

#[test]
fn accepts_model_with_lanes_choice_and_parallel_paths() {
    let model = parse(APPROVAL).expect("the approval model is valid");

    assert_eq!(model.id, "Process_Holiday");
    assert_eq!(model.nodes.len(), 10);
    assert_eq!(model.flows.len(), 10);
    assert_eq!(model.start_event().id, "Start");
    let review = model.node("Review").unwrap();
    assert_eq!(review.kind, NodeKind::UserTask);
    assert_eq!(review.role.as_deref(), Some("team-leads"));
    assert_eq!(model.lanes.len(), 2);
    assert_eq!(model.lanes[1].name.as_deref(), Some("Team leads"));
    assert_eq!(model.lanes[1].role.as_deref(), Some("team-leads"));
    assert_eq!(model.outgoing("Decision").count(), 2);
    assert_eq!(model.incoming("Join").count(), 2);
}

#[test]
fn accepts_simple_model_without_lanes() {
    let model = parse(&simple_with("")).unwrap();
    assert_eq!(model.node("T").unwrap().role, None);
}

#[test]
fn treats_plain_and_manual_tasks_as_user_tasks() {
    let xml = process(
        r#"<bpmn:startEvent id="S" /><bpmn:task id="A" /><bpmn:manualTask id="B" /><bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="A" />
<bpmn:sequenceFlow id="F2" sourceRef="A" targetRef="B" />
<bpmn:sequenceFlow id="F3" sourceRef="B" targetRef="E" />"#,
    );
    let model = parse(&xml).unwrap();
    assert_eq!(model.node("A").unwrap().kind, NodeKind::UserTask);
    assert_eq!(model.node("B").unwrap().kind, NodeKind::UserTask);
}

#[test]
fn rejects_invalid_xml() {
    assert_eq!(codes("<bpmn:definitions"), [ProblemCode::InvalidXml]);
}

#[test]
fn rejects_dtd_to_prevent_external_entities() {
    let xml = r#"<?xml version="1.0"?>
<!DOCTYPE d [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL">&xxe;</bpmn:definitions>"#;
    assert_eq!(codes(xml), [ProblemCode::InvalidXml]);
}

#[test]
fn rejects_document_that_is_not_bpmn() {
    assert_eq!(codes("<definitions />"), [ProblemCode::NotBpmn]);
}

#[test]
fn rejects_more_than_one_process() {
    let xml = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL">
<bpmn:process id="A" /><bpmn:process id="B" /></bpmn:definitions>"#;
    assert_eq!(codes(xml), [ProblemCode::ProcessCount]);
}

#[test]
fn rejects_unsupported_elements_with_their_id() {
    let problems = parse(&simple_with(r#"<bpmn:scriptTask id="Script" />"#)).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, ProblemCode::UnsupportedElement);
    assert_eq!(problems[0].element_id.as_deref(), Some("Script"));
}

#[test]
fn ignores_elements_other_tools_write_that_change_nothing() {
    // As a modeler like Camunda or Signavio writes them (issue #92).
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" id="D" targetNamespace="t">
  <bpmn:itemDefinition id="Item" structureRef="xsd:string" />
  <bpmn:message id="Message" name="Antrag" />
  <bpmn:resource id="Clerk" name="Sachbearbeitung" />
  <bpmn:category id="Category"><bpmn:categoryValue id="Value" value="Personal" /></bpmn:category>
  <bpmn:dataStore id="Store" name="Akte" />
  <bpmn:collaboration id="C">
    <bpmn:participant id="Pool" processRef="P" />
    <bpmn:participant id="Customer" name="Kunde" />
    <bpmn:textAnnotation id="Note"><bpmn:text>Hinweis</bpmn:text></bpmn:textAnnotation>
    <bpmn:association id="NoteLink" sourceRef="Note" targetRef="Pool" />
    <bpmn:group id="Group" categoryValueRef="Value" />
  </bpmn:collaboration>
  <bpmn:process id="P" isExecutable="true">
    <bpmn:property id="Total" name="Summe" itemSubjectRef="Item" />
    <bpmn:dataObject id="Request" itemSubjectRef="Item" />
    <bpmn:dataObjectReference id="RequestRef" name="Antrag" dataObjectRef="Request" />
    <bpmn:dataStoreReference id="StoreRef" dataStoreRef="Store" />
    <bpmn:group id="InnerGroup" categoryValueRef="Value" />
    <bpmn:startEvent id="S" />
    <bpmn:userTask id="T" name="Do it">
      <bpmn:dataOutputAssociation id="Out"><bpmn:targetRef>RequestRef</bpmn:targetRef></bpmn:dataOutputAssociation>
    </bpmn:userTask>
    <bpmn:endEvent id="E" />
    <bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="T" />
    <bpmn:sequenceFlow id="F2" sourceRef="T" targetRef="E" />
  </bpmn:process>
</bpmn:definitions>"#;
    let model = parse(xml).expect("elements without behaviour should be ignored");
    assert_eq!(model.nodes.len(), 3);
}

#[test]
fn still_rejects_elements_with_behaviour_beside_them() {
    let xml = simple_with(
        r#"<bpmn:dataObject id="Request" /><bpmn:intermediateThrowEvent id="Throw" />"#,
    );
    let problems = parse(&xml).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, ProblemCode::UnsupportedElement);
    assert_eq!(problems[0].element_id.as_deref(), Some("Throw"));
}

#[test]
fn reports_all_problems_at_once() {
    let xml = simple_with(r#"<bpmn:scriptTask id="A" /><bpmn:subProcess id="B" />"#);
    assert_eq!(
        codes(&xml),
        [
            ProblemCode::UnsupportedElement,
            ProblemCode::UnsupportedElement
        ]
    );
}

#[test]
fn rejects_timer_start_event() {
    let xml = process(
        r#"<bpmn:startEvent id="S"><bpmn:timerEventDefinition /></bpmn:startEvent>
<bpmn:endEvent id="E" /><bpmn:sequenceFlow id="F" sourceRef="S" targetRef="E" />"#,
    );
    assert_eq!(codes(&xml), [ProblemCode::UnsupportedEventDefinition]);
}

#[test]
fn rejects_multi_instance_task() {
    let xml = process(
        r#"<bpmn:startEvent id="S" /><bpmn:userTask id="T"><bpmn:multiInstanceLoopCharacteristics /></bpmn:userTask>
<bpmn:endEvent id="E" /><bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="T" /><bpmn:sequenceFlow id="F2" sourceRef="T" targetRef="E" />"#,
    );
    assert_eq!(codes(&xml), [ProblemCode::UnsupportedElement]);
}

#[test]
fn rejects_conditions_on_flows() {
    let xml = process(
        r#"<bpmn:startEvent id="S" /><bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F" sourceRef="S" targetRef="E"><bpmn:conditionExpression>x</bpmn:conditionExpression></bpmn:sequenceFlow>"#,
    );
    assert_eq!(codes(&xml), [ProblemCode::ConditionNotSupported]);
}

#[test]
fn rejects_duplicate_ids() {
    let xml = simple_with(r#"<bpmn:endEvent id="T" />"#);
    assert!(codes(&xml).contains(&ProblemCode::DuplicateId));
}

#[test]
fn rejects_missing_or_second_start_event() {
    let none = process(r#"<bpmn:endEvent id="E" />"#);
    assert_eq!(codes(&none), [ProblemCode::StartEventCount]);

    let two = simple_with(
        r#"<bpmn:startEvent id="S2" /><bpmn:sequenceFlow id="F3" sourceRef="S2" targetRef="T" />"#,
    );
    assert_eq!(codes(&two), [ProblemCode::StartEventCount]);
}

#[test]
fn rejects_missing_end_event() {
    let xml = process(r#"<bpmn:startEvent id="S" />"#);
    assert_eq!(codes(&xml), [ProblemCode::EndEventMissing]);
}

#[test]
fn rejects_flow_to_unknown_node() {
    let xml = simple_with(r#"<bpmn:sequenceFlow id="F3" sourceRef="T" targetRef="Nowhere" />"#);
    assert_eq!(codes(&xml), [ProblemCode::UnknownFlowReference]);
}

#[test]
fn rejects_task_with_two_outgoing_flows() {
    let xml = simple_with(r#"<bpmn:sequenceFlow id="F3" sourceRef="T" targetRef="E" />"#);
    assert_eq!(codes(&xml), [ProblemCode::InvalidFlowCount]);
}

#[test]
fn rejects_unnamed_choice_at_exclusive_gateway() {
    let xml = process(
        r#"<bpmn:startEvent id="S" /><bpmn:exclusiveGateway id="G" />
<bpmn:endEvent id="E1" /><bpmn:endEvent id="E2" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="G" />
<bpmn:sequenceFlow id="F2" name="yes" sourceRef="G" targetRef="E1" />
<bpmn:sequenceFlow id="F3" sourceRef="G" targetRef="E2" />"#,
    );
    let problems = parse(&xml).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, ProblemCode::UnnamedChoice);
    assert_eq!(problems[0].element_id.as_deref(), Some("F3"));
}

#[test]
fn rejects_parallel_gateway_that_splits_and_joins() {
    let xml = process(
        r#"<bpmn:startEvent id="S" /><bpmn:parallelGateway id="A" /><bpmn:parallelGateway id="B" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="A" />
<bpmn:sequenceFlow id="F2" sourceRef="A" targetRef="B" />
<bpmn:sequenceFlow id="F3" sourceRef="A" targetRef="B" />
<bpmn:sequenceFlow id="F4" sourceRef="B" targetRef="E" />
<bpmn:sequenceFlow id="F5" sourceRef="B" targetRef="E" />"#,
    );
    let problems = parse(&xml).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, ProblemCode::InvalidFlowCount);
    assert_eq!(problems[0].element_id.as_deref(), Some("B"));
}

#[test]
fn rejects_unreachable_nodes_and_dead_ends() {
    let xml = process(
        r#"<bpmn:startEvent id="S" /><bpmn:userTask id="Loop" /><bpmn:userTask id="Island" /><bpmn:endEvent id="E" />
<bpmn:exclusiveGateway id="G" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="G" />
<bpmn:sequenceFlow id="F2" name="done" sourceRef="G" targetRef="E" />
<bpmn:sequenceFlow id="F3" name="again" sourceRef="G" targetRef="Loop" />
<bpmn:sequenceFlow id="F4" sourceRef="Loop" targetRef="Loop" />
<bpmn:sequenceFlow id="F5" sourceRef="Island" targetRef="E" />"#,
    );
    let problems = parse(&xml).unwrap_err();
    let by_element: Vec<_> = problems
        .iter()
        .map(|problem| (problem.code, problem.element_id.as_deref()))
        .collect();
    assert_eq!(
        by_element,
        [
            (ProblemCode::InvalidFlowCount, Some("Island")),
            (ProblemCode::DeadEnd, Some("Loop")),
            (ProblemCode::Unreachable, Some("Island")),
        ]
    );
}

#[test]
fn rejects_lane_with_tasks_but_without_role() {
    let xml = simple_with(
        r#"<bpmn:laneSet id="LS"><bpmn:lane id="L" name="Somebody"><bpmn:flowNodeRef>T</bpmn:flowNodeRef></bpmn:lane></bpmn:laneSet>"#,
    );
    let problems = parse(&xml).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, ProblemCode::LaneWithoutRole);
    assert_eq!(problems[0].element_id.as_deref(), Some("L"));
}

#[test]
fn lane_without_tasks_needs_no_role() {
    let xml = simple_with(
        r#"<bpmn:laneSet id="LS"><bpmn:lane id="L"><bpmn:flowNodeRef>S</bpmn:flowNodeRef></bpmn:lane></bpmn:laneSet>"#,
    );
    assert!(parse(&xml).is_ok());
}

/// Start in a lane of `staff`, the task in a lane with the given attributes.
fn task_lane(attributes: &str) -> String {
    simple_with(&format!(
        r#"<bpmn:laneSet id="LS">
  <bpmn:lane id="Start" flowy:role="staff"><bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>E</bpmn:flowNodeRef></bpmn:lane>
  <bpmn:lane id="L" {attributes}><bpmn:flowNodeRef>T</bpmn:flowNodeRef></bpmn:lane>
</bpmn:laneSet>"#
    ))
}

#[test]
fn accepts_lane_of_the_creator_supervisor() {
    let model = parse(&task_lane(r#"flowy:performer="creator-supervisor""#)).unwrap();
    let task = model.node("T").unwrap();
    assert_eq!(task.performer, Some(Performer::CreatorSupervisor));
    assert_eq!(task.role, None);
    assert_eq!(model.node("S").unwrap().role.as_deref(), Some("staff"));
    assert_eq!(model.lanes[1].performer, Some(Performer::CreatorSupervisor));
    assert_eq!(Performer::CreatorSupervisor.key(), "creator-supervisor");
}

#[test]
fn rejects_unknown_performer() {
    let problems = parse(&task_lane(r#"flowy:performer="boss-of-boss""#)).unwrap_err();
    let found: Vec<_> = problems
        .iter()
        .map(|problem| (problem.code, problem.element_id.as_deref()))
        .collect();
    // Unknown, so the lane also has nobody to do its task.
    assert_eq!(
        found,
        [
            (ProblemCode::UnknownPerformer, Some("L")),
            (ProblemCode::LaneWithoutRole, Some("L")),
        ]
    );
}

#[test]
fn rejects_lane_with_role_and_performer() {
    let xml = task_lane(r#"flowy:role="leads" flowy:performer="creator-supervisor""#);
    assert_eq!(codes(&xml), [ProblemCode::LaneRoleAndPerformer]);
}

#[test]
fn rejects_start_event_in_the_supervisor_lane() {
    let xml = simple_with(
        r#"<bpmn:laneSet id="LS"><bpmn:lane id="L" flowy:performer="creator-supervisor"><bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>T</bpmn:flowNodeRef></bpmn:lane></bpmn:laneSet>"#,
    );
    let problems = parse(&xml).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, ProblemCode::StartLaneWithoutRole);
    assert_eq!(problems[0].element_id.as_deref(), Some("L"));
}

#[test]
fn rejects_nested_lanes() {
    let xml = simple_with(
        r#"<bpmn:laneSet id="LS"><bpmn:lane id="L" name="a"><bpmn:childLaneSet id="C" /></bpmn:lane></bpmn:laneSet>"#,
    );
    assert_eq!(codes(&xml), [ProblemCode::UnsupportedElement]);
}

#[test]
fn reads_the_catalog_element_of_tasks() {
    let xml = process(
        r#"<bpmn:startEvent id="S" />
<bpmn:userTask id="T" name="Check" flowy:element="check-request" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="T" />
<bpmn:sequenceFlow id="F2" sourceRef="T" targetRef="E" />"#,
    );
    let model = parse(&xml).unwrap();
    assert_eq!(
        model.node("T").unwrap().element.as_deref(),
        Some("check-request")
    );
    assert_eq!(model.node("S").unwrap().element, None);
}

#[test]
fn lists_references_also_of_unfinished_drafts() {
    // No end event and an unsupported element: not deployable, but readable.
    let xml = process(
        r#"<bpmn:laneSet id="LS">
  <bpmn:lane id="A" flowy:role="staff" /><bpmn:lane id="B" flowy:role="leads" />
  <bpmn:lane id="C" flowy:role="staff" /><bpmn:lane id="D" flowy:performer="creator-supervisor" />
</bpmn:laneSet>
<bpmn:task id="T1" flowy:element="write" /><bpmn:manualTask id="T2" flowy:element="check" />
<bpmn:userTask id="T3" flowy:element="write">
  <bpmn:extensionElements><flowy:data field="days" /><flowy:data field="note" use="show" /></bpmn:extensionElements>
</bpmn:userTask>
<bpmn:userTask id="T4" />
<bpmn:subProcess id="X" />"#,
    );
    assert_eq!(
        references(&xml),
        References {
            roles: vec!["leads".to_owned(), "staff".to_owned()],
            elements: vec!["check".to_owned(), "write".to_owned()],
            // No lane lists the tasks, so they are open to everyone.
            everyone: ["T1", "T2", "T3", "T4"].map(str::to_owned).to_vec(),
            data_fields: vec!["days".to_owned(), "note".to_owned()],
        }
    );
    assert_eq!(references("<not xml"), References::default());
}

#[test]
fn reads_the_data_fields_of_tasks_and_the_fixed_ones_of_the_process() {
    let xml = APPROVAL
        .replace(
            r#"<bpmn:userTask id="Request" name="Fill in request" />"#,
            r#"<bpmn:userTask id="Request" name="Fill in request">
      <bpmn:extensionElements>
        <flowy:data field="days" use="enter" required="true" />
        <flowy:data field="note" />
      </bpmn:extensionElements>
    </bpmn:userTask>"#,
        )
        .replace(
            r#"<bpmn:userTask id="Review" name="Review request" />"#,
            r#"<bpmn:userTask id="Review" name="Review request">
      <bpmn:extensionElements><flowy:data field="days" use="show" required="true" /></bpmn:extensionElements>
    </bpmn:userTask>"#,
        )
        .replace(
            r#"isExecutable="true">"#,
            r#"isExecutable="true">
    <bpmn:extensionElements><flowy:fixed field="days" /><flowy:fixed field="days" /></bpmn:extensionElements>"#,
        );
    let model = parse(&xml).unwrap();
    let request = model.node("Request").unwrap();
    assert_eq!(
        request.data,
        [
            DataRef {
                field: "days".to_owned(),
                data_use: DataUse::Enter,
                required: true
            },
            DataRef {
                field: "note".to_owned(),
                data_use: DataUse::Enter,
                required: false
            },
        ]
    );
    // Showing never requires a value.
    assert_eq!(
        model.node("Review").unwrap().data,
        [DataRef {
            field: "days".to_owned(),
            data_use: DataUse::Show,
            required: false
        }]
    );
    assert_eq!(model.fixed, ["days"]);
    assert_eq!(model.data_fields(), ["days", "note"]);
    assert_eq!(references(&xml).data_fields, ["days", "note"]);

    let twice = xml.replace(
        r#"<flowy:data field="note" />"#,
        r#"<flowy:data field="days" />"#,
    );
    assert_eq!(codes(&twice), [ProblemCode::InvalidDataUse]);
    let unknown_use = xml.replace(
        r#"<flowy:data field="note" />"#,
        r#"<flowy:data field="note" use="edit" />"#,
    );
    assert_eq!(codes(&unknown_use), [ProblemCode::InvalidDataUse]);
    let no_field = xml.replace(r#"<flowy:data field="note" />"#, "<flowy:data />");
    assert_eq!(codes(&no_field), [ProblemCode::InvalidDataUse]);
}

/// Start → Request (enters days) → Doc → Hook → Mail → end.
fn automated(doc: &str, hook: &str, mail: &str) -> String {
    process(&format!(
        r#"<bpmn:startEvent id="S" />
<bpmn:userTask id="Request"><bpmn:extensionElements><flowy:data field="days" /></bpmn:extensionElements></bpmn:userTask>
<bpmn:serviceTask id="Doc" flowy:action="document"><bpmn:extensionElements>{doc}</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:serviceTask id="Hook" flowy:action="webhook"><bpmn:extensionElements>{hook}</bpmn:extensionElements></bpmn:serviceTask>
<bpmn:sendTask id="Mail"><bpmn:extensionElements>{mail}</bpmn:extensionElements></bpmn:sendTask>
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="Request" />
<bpmn:sequenceFlow id="F2" sourceRef="Request" targetRef="Doc" />
<bpmn:sequenceFlow id="F3" sourceRef="Doc" targetRef="Hook" />
<bpmn:sequenceFlow id="F4" sourceRef="Hook" targetRef="Mail" />
<bpmn:sequenceFlow id="F5" sourceRef="Mail" targetRef="E" />"#
    ))
}

const DOC: &str =
    r#"<flowy:document name="antrag-{{vorgang.id}}.json">{"tage": {{days}}}</flowy:document>"#;
const HOOK: &str =
    r#"<flowy:webhook url="https://hr.example/api" auth="hmac" credential="hr" document="Doc" />"#;
const MAIL: &str = r#"<flowy:mail to="{{ersteller.email}}, hr@example.org" subject="Urlaub" attachments="Doc">Hallo {{ersteller.name}}</flowy:mail>"#;

#[test]
fn reads_webhook_mail_and_document_tasks() {
    use flowy_bpmn_model::Automation;
    use flowy_bpmn_model::automation::WebhookAuth;
    let model = parse(&automated(DOC, HOOK, MAIL)).unwrap();
    let Some(Automation::Document(doc)) = &model.node("Doc").unwrap().automation else {
        panic!("a document task");
    };
    assert_eq!(doc.name, "antrag-{{vorgang.id}}.json");
    assert_eq!(doc.body, r#"{"tage": {{days}}}"#);
    let hook = model.node("Hook").unwrap();
    assert_eq!(hook.kind, NodeKind::Automatic);
    let Some(Automation::Webhook(hook)) = &hook.automation else {
        panic!("a webhook");
    };
    assert_eq!(
        (hook.method.as_str(), hook.auth),
        ("POST", WebhookAuth::Hmac)
    );
    assert_eq!(hook.content_type, "application/json");
    assert_eq!(hook.document.as_deref(), Some("Doc"));
    let Some(Automation::Mail(mail)) = &model.node("Mail").unwrap().automation else {
        panic!("a mail");
    };
    assert_eq!(mail.attachments, ["Doc"]);
    assert_eq!(mail.body, "Hallo {{ersteller.name}}");
}

#[test]
fn checks_the_settings_of_automatic_tasks() {
    let problem = |doc: &str, hook: &str, mail: &str| codes(&automated(doc, hook, mail));
    // Missing body, unknown extension, no credential, unknown placeholder, bad attachment.
    assert_eq!(
        problem(
            r#"<flowy:document name="a.exe">x</flowy:document>"#,
            HOOK,
            MAIL
        ),
        [ProblemCode::InvalidAutomation]
    );
    assert_eq!(
        problem(DOC, r#"<flowy:webhook url="https://x" />"#, MAIL),
        [ProblemCode::InvalidAutomation]
    );
    assert_eq!(
        problem(
            DOC,
            r#"<flowy:webhook url="https://x" auth="header" header="Authorization">{}</flowy:webhook>"#,
            MAIL
        ),
        [ProblemCode::InvalidAutomation]
    );
    assert_eq!(
        problem(
            DOC,
            HOOK,
            r#"<flowy:mail to="{{chef}}" subject="x">y</flowy:mail>"#
        ),
        [ProblemCode::UnknownPlaceholder]
    );
    assert_eq!(
        problem(
            DOC,
            HOOK,
            r#"<flowy:mail to="a@b.c" subject="x" attachments="Request">y</flowy:mail>"#
        ),
        [ProblemCode::InvalidAutomation]
    );
    assert_eq!(problem(DOC, "", MAIL), [ProblemCode::InvalidAutomation]);

    // Nobody could make a choice right after an automatic task.
    let xml = automated(DOC, HOOK, MAIL).replace(
        r#"<bpmn:sequenceFlow id="F5" sourceRef="Mail" targetRef="E" />"#,
        r#"<bpmn:exclusiveGateway id="G" />
<bpmn:sequenceFlow id="F5" sourceRef="Mail" targetRef="G" />
<bpmn:sequenceFlow id="F6" name="a" sourceRef="G" targetRef="E" />
<bpmn:sequenceFlow id="F7" name="b" sourceRef="G" targetRef="E" />"#,
    );
    assert_eq!(codes(&xml), [ProblemCode::ChoiceAfterAutomation]);
}

/// Request → document → call task → end (ADR 19).
fn calling(call: &str) -> String {
    process(&format!(
        r#"<bpmn:startEvent id="S" />
<bpmn:userTask id="Request"><bpmn:extensionElements><flowy:data field="days" /></bpmn:extensionElements></bpmn:userTask>
<bpmn:serviceTask id="Doc" flowy:action="document"><bpmn:extensionElements>{DOC}</bpmn:extensionElements></bpmn:serviceTask>
{call}
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="Request" />
<bpmn:sequenceFlow id="F2" sourceRef="Request" targetRef="Doc" />
<bpmn:sequenceFlow id="F3" sourceRef="Doc" targetRef="Call" />
<bpmn:sequenceFlow id="F4" sourceRef="Call" targetRef="E" />"#
    ))
}

const LAPTOP: &str = "6f1c2b3a-0000-4000-8000-000000000001";

#[test]
fn reads_and_checks_call_tasks() {
    let xml = calling(&format!(
        r#"<bpmn:callActivity id="Call" name="Laptop" flowy:process="{LAPTOP}" flowy:documents="Doc">
  <bpmn:extensionElements><flowy:data field="serial" /></bpmn:extensionElements>
</bpmn:callActivity>"#
    ));
    let model = parse(&xml).unwrap();
    let call = model.node("Call").unwrap();
    assert_eq!(call.kind, flowy_bpmn_model::NodeKind::Call);
    let target = call.call.as_ref().unwrap();
    assert_eq!(target.process.to_string(), LAPTOP);
    assert_eq!(target.documents, ["Doc"]);
    assert_eq!(call.data[0].field, "serial");

    assert_eq!(
        target.process,
        CalledFlow::Id(LAPTOP.parse().unwrap()),
        "drafts from before process keys name the flow by its Store id"
    );

    // The standard names the flow by its process key (issue #98), also with a prefix.
    for called in ["laptop-bestellen", "flowy:laptop-bestellen"] {
        let standard = calling(&format!(
            r#"<bpmn:callActivity id="Call" calledElement="{called}" flowy:process="{LAPTOP}" />"#
        ));
        let model = parse(&standard).unwrap();
        assert_eq!(
            model.node("Call").unwrap().call.as_ref().unwrap().process,
            CalledFlow::Key("laptop-bestellen".to_owned())
        );
    }
    let not_a_key = calling(r#"<bpmn:callActivity id="Call" calledElement="Laptop Bestellen" />"#);
    assert_eq!(codes(&not_a_key), [ProblemCode::InvalidCall]);

    // Without a flow, with a flow that is no id, or with something that is no document task.
    let missing = calling(r#"<bpmn:callActivity id="Call" />"#);
    assert_eq!(codes(&missing), [ProblemCode::InvalidCall]);
    let no_id = calling(r#"<bpmn:callActivity id="Call" flowy:process="laptop" />"#);
    assert_eq!(codes(&no_id), [ProblemCode::InvalidCall]);
    let no_document = calling(&format!(
        r#"<bpmn:callActivity id="Call" flowy:process="{LAPTOP}" flowy:documents="Request" />"#
    ));
    assert_eq!(codes(&no_document), [ProblemCode::InvalidCall]);

    // Nobody could choose right after it: the flow goes on by itself.
    let choice = xml.replace(
        r#"<bpmn:sequenceFlow id="F4" sourceRef="Call" targetRef="E" />"#,
        r#"<bpmn:exclusiveGateway id="G" />
<bpmn:sequenceFlow id="F4" sourceRef="Call" targetRef="G" />
<bpmn:sequenceFlow id="F5" name="a" sourceRef="G" targetRef="E" />
<bpmn:sequenceFlow id="F6" name="b" sourceRef="G" targetRef="E" />"#,
    );
    assert_eq!(codes(&choice), [ProblemCode::ChoiceAfterCall]);
}

#[test]
fn reads_and_checks_call_mappings() {
    let mapped = |entries: &str| {
        calling(&format!(
            r#"<bpmn:callActivity id="Call" flowy:process="{LAPTOP}">
  <bpmn:extensionElements><flowy:data field="serial" />{entries}</bpmn:extensionElements>
</bpmn:callActivity>"#
        ))
    };
    let xml = mapped(
        r#"<flowy:send from="start" to="ready-by" offset="-7" /><flowy:receive from="device" to="serial" />"#,
    );
    let model = parse(&xml).unwrap();
    let call = model.node("Call").unwrap().call.clone().unwrap();
    assert_eq!(call.send[0].from, "start");
    assert_eq!(call.send[0].to, "ready-by");
    assert_eq!(call.send[0].offset, Some(Offset(-700)));
    assert_eq!(call.receive[0].to, "serial");
    assert_eq!(call.receive[0].offset, None);
    let fields = flowy_bpmn_model::references(&xml).data_fields;
    assert_eq!(fields, ["days", "device", "ready-by", "serial", "start"]);

    // Without both keys, with an offset that is no number, back into a field
    // the task does not enter, or two values for one field.
    for entries in [
        r#"<flowy:send from="start" />"#,
        r#"<flowy:send from="start" to="ready-by" offset="7 days" />"#,
    ] {
        assert_eq!(codes(&mapped(entries)), [ProblemCode::InvalidCall]);
    }
    for entries in [
        r#"<flowy:receive from="device" to="price" />"#,
        r#"<flowy:send from="a" to="b" /><flowy:send from="c" to="b" />"#,
    ] {
        assert_eq!(codes(&mapped(entries)), [ProblemCode::InvalidMapping]);
    }
}

#[test]
fn forms_process_keys_from_names() {
    assert_eq!(
        process_key("Urlaubsantrag stellen"),
        "urlaubsantrag-stellen"
    );
    assert_eq!(
        process_key("  Größe ändern / Übergabe!  "),
        "groesse-aendern-uebergabe"
    );
    assert_eq!(process_key("2. Mahnung"), "flow-2-mahnung");
    assert_eq!(process_key("???"), "flow");
    // A key never looks like a Store id, so references tell them apart.
    assert_eq!(process_key(LAPTOP), format!("flow-{LAPTOP}"));
    let long = process_key(&"Sehr langer Name ".repeat(10));
    assert!(long.len() <= 60 && !long.ends_with('-'), "{long}");
}

#[test]
fn sets_the_process_id_and_what_refers_to_it() {
    let pools = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:bpmndi="http://www.omg.org/spec/BPMN/20100524/DI" id="D">
  <bpmn:collaboration id="C"><bpmn:participant id="Pool" processRef="Process_1" /></bpmn:collaboration>
  <bpmn:process id="Process_1"><bpmn:startEvent id="Process_1_start" /></bpmn:process>
  <bpmndi:BPMNDiagram id="Diagram"><bpmndi:BPMNPlane id="Plane" bpmnElement="C" /></bpmndi:BPMNDiagram>
</bpmn:definitions>"#;
    let changed = with_process_id(pools, "urlaub").unwrap();
    assert!(changed.contains(r#"processRef="urlaub""#));
    assert!(changed.contains(r#"<bpmn:process id="urlaub">"#));
    assert!(
        changed.contains(r#"id="Process_1_start""#),
        "other ids stay"
    );
    assert!(changed.contains(r#"bpmnElement="C""#));

    // Without pools the diagram refers to the process itself.
    let plain = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:bpmndi="http://www.omg.org/spec/BPMN/20100524/DI" id="D">
  <bpmn:process id="P"><bpmn:startEvent id="S" /></bpmn:process>
  <bpmndi:BPMNDiagram id="Diagram"><bpmndi:BPMNPlane id="Plane" bpmnElement="P" /></bpmndi:BPMNDiagram>
</bpmn:definitions>"#;
    let changed = with_process_id(plain, "urlaub").unwrap();
    assert!(changed.contains(r#"<bpmn:process id="urlaub">"#));
    assert!(changed.contains(r#"bpmnElement="urlaub""#));
    assert_eq!(
        with_process_id(&changed, "urlaub").as_deref(),
        Some(changed.as_str())
    );

    // Nothing to set: no key, broken XML, or no single process.
    assert_eq!(with_process_id(plain, "Urlaub Antrag"), None);
    assert_eq!(with_process_id("<bpmn:definitions", "urlaub"), None);
    let two = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL">
<bpmn:process id="A" /><bpmn:process id="B" /></bpmn:definitions>"#;
    assert_eq!(with_process_id(two, "urlaub"), None);
}

/// The holiday request in the standard form of issues #93 and #97: roles as
/// resources, data fields as data objects with associations.
const STANDARD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:xsd="http://www.w3.org/2001/XMLSchema" id="D" targetNamespace="t">
  <bpmn:itemDefinition id="Item_tage" structureRef="xsd:decimal" />
  <bpmn:itemDefinition id="Item_notiz" structureRef="xsd:string" />
  <bpmn:resource id="Role_staff" name="Mitarbeitende" />
  <bpmn:resource id="Performer_creator-supervisor" name="Vorgesetzte" />
  <bpmn:process id="urlaub">
    <bpmn:dataObject id="Field_tage" name="Tage" itemSubjectRef="Item_tage" />
    <bpmn:dataObject id="Field_notiz" name="Notiz" itemSubjectRef="Item_notiz" />
    <bpmn:laneSet id="LS">
      <bpmn:lane id="Staff" name="Mitarbeitende" partitionElementRef="Role_staff">
        <bpmn:flowNodeRef>S</bpmn:flowNodeRef><bpmn:flowNodeRef>Request</bpmn:flowNodeRef><bpmn:flowNodeRef>E</bpmn:flowNodeRef>
      </bpmn:lane>
      <bpmn:lane id="Boss" name="Vorgesetzte" partitionElementRef="Performer_creator-supervisor">
        <bpmn:flowNodeRef>Review</bpmn:flowNodeRef>
      </bpmn:lane>
    </bpmn:laneSet>
    <bpmn:startEvent id="S" />
    <bpmn:userTask id="Request" name="Antrag">
      <bpmn:ioSpecification id="Request_io">
        <bpmn:dataOutput id="Request_enter_tage" itemSubjectRef="Item_tage" />
        <bpmn:dataOutput id="Request_enter_notiz" itemSubjectRef="Item_notiz" />
        <bpmn:inputSet id="Request_inputs" />
        <bpmn:outputSet id="Request_outputs">
          <bpmn:dataOutputRefs>Request_enter_tage</bpmn:dataOutputRefs>
          <bpmn:dataOutputRefs>Request_enter_notiz</bpmn:dataOutputRefs>
          <bpmn:optionalOutputRefs>Request_enter_notiz</bpmn:optionalOutputRefs>
        </bpmn:outputSet>
      </bpmn:ioSpecification>
      <bpmn:dataOutputAssociation id="Request_to_tage"><bpmn:sourceRef>Request_enter_tage</bpmn:sourceRef><bpmn:targetRef>Field_tage</bpmn:targetRef></bpmn:dataOutputAssociation>
      <bpmn:dataOutputAssociation id="Request_to_notiz"><bpmn:sourceRef>Request_enter_notiz</bpmn:sourceRef><bpmn:targetRef>Field_notiz</bpmn:targetRef></bpmn:dataOutputAssociation>
      <bpmn:potentialOwner id="Request_owner"><bpmn:resourceRef>Role_staff</bpmn:resourceRef></bpmn:potentialOwner>
    </bpmn:userTask>
    <bpmn:userTask id="Review" name="Prüfen">
      <bpmn:ioSpecification id="Review_io">
        <bpmn:dataInput id="Review_show_tage" itemSubjectRef="Item_tage" />
        <bpmn:inputSet id="Review_inputs"><bpmn:dataInputRefs>Review_show_tage</bpmn:dataInputRefs></bpmn:inputSet>
        <bpmn:outputSet id="Review_outputs" />
      </bpmn:ioSpecification>
      <bpmn:dataInputAssociation id="Review_from_tage"><bpmn:sourceRef>Field_tage</bpmn:sourceRef><bpmn:targetRef>Review_show_tage</bpmn:targetRef></bpmn:dataInputAssociation>
    </bpmn:userTask>
    <bpmn:endEvent id="E" />
    <bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="Request" />
    <bpmn:sequenceFlow id="F2" sourceRef="Request" targetRef="Review" />
    <bpmn:sequenceFlow id="F3" sourceRef="Review" targetRef="E" />
  </bpmn:process>
</bpmn:definitions>"#;

#[test]
fn reads_roles_and_data_fields_in_their_standard_form() {
    let model = parse(STANDARD).expect("the standard form is understood");
    assert_eq!(
        model.node("Request").unwrap().role.as_deref(),
        Some("staff")
    );
    assert_eq!(
        model.node("Review").unwrap().performer,
        Some(Performer::CreatorSupervisor)
    );
    let enter = |field: &str, required| DataRef {
        field: field.to_owned(),
        data_use: DataUse::Enter,
        required,
    };
    assert_eq!(
        model.node("Request").unwrap().data,
        [enter("tage", true), enter("notiz", false)],
        "an optional output need not be filled in"
    );
    assert_eq!(
        model.node("Review").unwrap().data,
        [DataRef {
            field: "tage".to_owned(),
            data_use: DataUse::Show,
            required: false,
        }]
    );

    let found = references(STANDARD);
    assert_eq!(found.roles, ["staff"]);
    assert_eq!(found.data_fields, ["notiz", "tage"]);
    assert!(found.everyone.is_empty(), "{:?}", found.everyone);

    // A lane must not name two different owners in both forms.
    let both = STANDARD.replace(
        r#"partitionElementRef="Role_staff""#,
        r#"partitionElementRef="Role_staff" xmlns:flowy="urn:flowy:bpmn:1" flowy:role="team-leads""#,
    );
    assert_eq!(codes(&both), [ProblemCode::LaneRoleAndPerformer]);
    let same = STANDARD.replace(
        r#"partitionElementRef="Role_staff""#,
        r#"partitionElementRef="Role_staff" xmlns:flowy="urn:flowy:bpmn:1" flowy:role="staff""#,
    );
    assert!(parse(&same).is_ok());
}

#[test]
fn says_in_the_standard_whether_a_flow_can_be_started() {
    // Only documented flows are not executable (issue #153).
    let set = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL"><bpmn:process id="urlaub" name="Urlaub" isExecutable="true" /></bpmn:definitions>"#;
    let documented = with_flow_identity(set, "urlaub", "Urlaub", false).unwrap();
    assert!(
        documented.contains(r#"<bpmn:process id="urlaub" name="Urlaub" isExecutable="false" />"#),
        "{documented}"
    );
    let started = with_flow_identity(&documented, "urlaub", "Urlaub", true).unwrap();
    assert_eq!(started, set);
    // Without the attribute, it is added.
    let bare = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL"><bpmn:process id="urlaub" name="Urlaub" /></bpmn:definitions>"#;
    let added = with_flow_identity(bare, "urlaub", "Urlaub", false).unwrap();
    assert!(
        added.contains(r#"<bpmn:process id="urlaub" isExecutable="false" name="Urlaub" />"#),
        "{added}"
    );
}

#[test]
fn names_the_process_and_its_pool_like_the_flow() {
    let pools = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" id="D">
  <bpmn:collaboration id="C"><bpmn:participant id="Pool" name="Alt" processRef="Process_1" /><bpmn:participant id="Kunde" name="Kunde" /></bpmn:collaboration>
  <bpmn:process id="Process_1"><bpmn:startEvent id="S" name="Alt" /></bpmn:process>
</bpmn:definitions>"#;
    let changed = with_process_id_and_name(pools, "urlaub", "Urlaub & \"Freizeit\"").unwrap();
    let named = r#"name="Urlaub &amp; &quot;Freizeit&quot;""#;
    assert!(
        changed.contains(&format!(
            r#"<bpmn:participant id="Pool" {named} processRef="urlaub" />"#
        )),
        "{changed}"
    );
    assert!(
        changed.contains(&format!(r#"<bpmn:process id="urlaub" {named}>"#)),
        "{changed}"
    );
    // Other pools and elements keep their names.
    assert!(changed.contains(r#"<bpmn:participant id="Kunde" name="Kunde" />"#));
    assert!(changed.contains(r#"<bpmn:startEvent id="S" name="Alt" />"#));
    // A process without a name gets one.
    let unnamed = r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL"><bpmn:process id="P" isExecutable="true" /></bpmn:definitions>"#;
    assert!(
        with_process_id_and_name(unnamed, "urlaub", "Urlaub")
            .unwrap()
            .contains(r#"<bpmn:process id="urlaub" name="Urlaub" isExecutable="true" />"#)
    );
    assert_eq!(
        with_process_id_and_name(&changed, "urlaub", "Urlaub & \"Freizeit\"").as_deref(),
        Some(changed.as_str()),
        "nothing to change the second time"
    );
}

#[test]
fn renames_the_calls_that_bear_the_old_name_of_their_flow() {
    let id = uuid::Uuid::parse_str("8f1f6c52-3c1e-4a4b-9f43-6a8f2d0c1a11").unwrap();
    let calling = format!(
        r#"<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:flowy="urn:flowy:bpmn:1" id="D">
  <bpmn:process id="onboarding">
    <bpmn:callActivity id="A" name="Laptop" calledElement="laptop" />
    <bpmn:callActivity id="B" name="Gerät besorgen" calledElement="laptop" />
    <bpmn:callActivity id="C" name="Laptop" flowy:process="{id}" />
    <bpmn:callActivity id="D" name="Laptop" calledElement="telefon" />
    <bpmn:task id="E" name="Laptop" />
  </bpmn:process>
</bpmn:definitions>"#
    );
    let changed = with_calls_renamed(&calling, id, "laptop", "Laptop", "Laptop & Zubehör").unwrap();
    let renamed = r#"name="Laptop &amp; Zubehör""#;
    assert!(
        changed.contains(&format!(r#"id="A" {renamed} calledElement="laptop""#)),
        "{changed}"
    );
    assert!(
        changed.contains(&format!(r#"id="C" {renamed} flowy:process"#)),
        "{changed}"
    );
    // Own names, other flows and other elements stay.
    assert!(
        changed.contains(r#"id="B" name="Gerät besorgen""#),
        "{changed}"
    );
    assert!(
        changed.contains(r#"id="D" name="Laptop" calledElement="telefon""#),
        "{changed}"
    );
    assert!(changed.contains(r#"id="E" name="Laptop""#), "{changed}");
    assert_eq!(
        with_calls_renamed(&changed, id, "laptop", "Laptop", "Laptop & Zubehör"),
        None
    );
}

#[test]
fn reads_and_checks_durations_in_working_days() {
    use flowy_bpmn_model::durations::Duration;
    let task = |duration: &str| {
        simple_with("").replace(
            r#"<bpmn:userTask id="T" name="Do it" />"#,
            &format!(r#"<bpmn:userTask id="T" name="Do it" flowy:duration="{duration}" />"#),
        )
    };
    let read = |value: &str| parse(&task(value)).unwrap().node("T").unwrap().duration;
    assert_eq!(read(" 3 "), Some(Duration::Quarters(12)));
    assert_eq!(
        read("1.5"),
        Some(Duration::Quarters(6)),
        "quarters of a day (issue #151)"
    );
    assert_eq!(read("0.25"), Some(Duration::Quarters(1)));
    assert_eq!(read("PT4H"), Some(Duration::Hours(4)), "whole hours");
    for wrong in [
        "0", "1.3", "1,5", "drei", "-2", "261", "1e2", "PT0H", "PT1.5H", "PT2081H", "P1D",
    ] {
        assert_eq!(
            codes(&task(wrong)),
            [ProblemCode::InvalidDuration],
            "{wrong}"
        );
    }
    // Automatic tasks run at once, call tasks take as long as their flow (ADR 22).
    let call = r#"<bpmn:callActivity id="Call" calledElement="laptop" />"#;
    let automatic = calling(call).replace(
        r#"flowy:action="document">"#,
        r#"flowy:action="document" flowy:duration="2">"#,
    );
    assert_eq!(codes(&automatic), [ProblemCode::InvalidDuration]);
    let timed_call = r#"<bpmn:callActivity id="Call" calledElement="laptop" flowy:duration="5" />"#;
    assert_eq!(codes(&calling(timed_call)), [ProblemCode::InvalidDuration]);
}

#[test]
fn throughput_is_the_longest_way_in_working_days() {
    use flowy_bpmn_model::durations::Throughput;
    // Request (2) → choice: Short (1) or Long (3) → Call (the called flow's 4) → end;
    // Long may send the request back.
    let xml = process(
        r#"<bpmn:startEvent id="S" />
<bpmn:userTask id="Request" flowy:duration="2" />
<bpmn:exclusiveGateway id="G" />
<bpmn:userTask id="Short" flowy:duration="1" />
<bpmn:userTask id="Long" flowy:duration="3" />
<bpmn:exclusiveGateway id="Back" />
<bpmn:userTask id="Plain" />
<bpmn:callActivity id="Call" calledElement="laptop" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="Request" />
<bpmn:sequenceFlow id="F2" sourceRef="Request" targetRef="G" />
<bpmn:sequenceFlow id="F3" name="kurz" sourceRef="G" targetRef="Short" />
<bpmn:sequenceFlow id="F4" name="lang" sourceRef="G" targetRef="Long" />
<bpmn:sequenceFlow id="F5" sourceRef="Long" targetRef="Back" />
<bpmn:sequenceFlow id="F6" name="zurück" sourceRef="Back" targetRef="Request" />
<bpmn:sequenceFlow id="F7" name="weiter" sourceRef="Back" targetRef="Plain" />
<bpmn:sequenceFlow id="F8" sourceRef="Short" targetRef="Plain" />
<bpmn:sequenceFlow id="F9" sourceRef="Plain" targetRef="Call" />
<bpmn:sequenceFlow id="F10" sourceRef="Call" targetRef="E" />"#,
    );
    let model = parse(&xml).unwrap();
    let day = DEFAULT_DAY_MINUTES;
    assert_eq!(
        model.throughput(|_| Some(4.0), day),
        Some(Throughput {
            days: 9.0,
            without: 1
        })
    );
    // A called flow without durations is not known either.
    assert_eq!(
        model.throughput(|_| None, day),
        Some(Throughput {
            days: 5.0,
            without: 2
        })
    );
    assert_eq!(
        parse(&simple_with(""))
            .unwrap()
            .throughput(|_| Some(4.0), day),
        None
    );
    // What is left after a task, without the task itself.
    assert_eq!(model.days_after("Request", |_| Some(4.0), day), 7.0);
    assert_eq!(model.days_after("Call", |_| Some(4.0), day), 0.0);
}

#[test]
fn quarters_and_hours_add_up_with_the_working_day() {
    use flowy_bpmn_model::durations::Throughput;
    // Request (half a day) → Check (4 hours) → Call (the called flow's 1.25 days).
    let xml = process(
        r#"<bpmn:startEvent id="S" />
<bpmn:userTask id="Request" flowy:duration="0.5" />
<bpmn:userTask id="Check" flowy:duration="PT4H" />
<bpmn:callActivity id="Call" calledElement="laptop" />
<bpmn:endEvent id="E" />
<bpmn:sequenceFlow id="F1" sourceRef="S" targetRef="Request" />
<bpmn:sequenceFlow id="F2" sourceRef="Request" targetRef="Check" />
<bpmn:sequenceFlow id="F3" sourceRef="Check" targetRef="Call" />
<bpmn:sequenceFlow id="F4" sourceRef="Call" targetRef="E" />"#,
    );
    let model = parse(&xml).unwrap();
    let throughput = |day| model.throughput(|_| Some(1.25), day).unwrap();
    assert_eq!(
        throughput(DEFAULT_DAY_MINUTES),
        Throughput {
            days: 2.25,
            without: 0
        }
    );
    // With six-hour days, four hours are two thirds of a day.
    assert_eq!(throughput(6 * 60).days, 2.42);
    assert_eq!(
        model.days_after("Request", |_| Some(1.25), DEFAULT_DAY_MINUTES),
        1.75
    );
}

#[test]
fn durations_are_written_back_and_due_in_whole_days() {
    use flowy_bpmn_model::durations::{Duration, due_days};
    assert_eq!(Duration::Quarters(6).attribute(), "1.5");
    assert_eq!(Duration::Quarters(8).attribute(), "2");
    assert_eq!(Duration::Quarters(1).attribute(), "0.25");
    assert_eq!(Duration::Hours(4).attribute(), "PT4H");
    assert_eq!(Duration::Hours(4).days(DEFAULT_DAY_MINUTES), 0.5);
    assert_eq!(due_days(1.5), 2, "rounded up to whole working days");
    assert_eq!(due_days(0.25), 1);
    assert_eq!(due_days(2.0), 2);
}

#[test]
fn documentation_leaves_out_the_flows_it_may_not_name() {
    let id = "6f1c2d3e-4a5b-4c6d-8e7f-901234567890";
    let calling = process(&format!(
        r#"<bpmn:callActivity id="A" name="Laptop" calledElement="laptop" />
<bpmn:callActivity id="B" name="Geheim" calledElement="bpmn:geheim" flowy:documents="Vertrag" />
<bpmn:callActivity id="C" name="Alt" flowy:process="{id}" />"#
    ));
    let changed = without_hidden_calls(&calling, |key| key == "laptop").unwrap();
    assert!(
        changed.contains(r#"id="A" name="Laptop" calledElement="laptop" />"#),
        "{changed}"
    );
    assert!(
        changed.contains(r#"id="B" name="Geheim" flowy:documents="Vertrag" />"#),
        "{changed}"
    );
    assert!(changed.contains(r#"id="C" name="Alt" />"#), "{changed}");
    assert!(
        !changed.contains("geheim") && !changed.contains(id),
        "{changed}"
    );
    assert_eq!(without_hidden_calls("<no", |_| true), None);
}
