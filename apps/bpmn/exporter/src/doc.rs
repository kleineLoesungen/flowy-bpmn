//! The documentation of a flow, built once and the same for every target
//! (ADR 25). Targets only write it in their own form.
//!
//! What may leave flowy depends on the flow's visibility: public flows in
//! full, locked flows by name, secret flows not at all.

use flowy_runtime::Language;

use crate::words;
use std::collections::{BTreeMap, HashSet, VecDeque};

use flowy_bpmn_model::automation::Automation;
use flowy_bpmn_model::call::CalledFlow;
use flowy_bpmn_model::process_key;
use flowy_bpmn_model::{DataUse, Node, NodeKind, Performer, ProcessModel};
use uuid::Uuid;

use crate::sources::{Deployment, Flow, RunTimes};

/// How much of a flow a target shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Full,
    /// Locked flows: name, visibility and link only.
    NameOnly,
}

impl Shown {
    /// Stored with each export, so a change of visibility rewrites the flow.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::NameOnly => "name",
        }
    }

    /// What a flow's visibility lets out of flowy; `None` for secret flows.
    pub fn of(visibility: &str) -> Option<Self> {
        match visibility {
            "public" => Some(Self::Full),
            "locked" => Some(Self::NameOnly),
            _ => None,
        }
    }
}

/// Everything a target writes about one flow.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowDoc {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    /// Opens the flow in flowy; over the query, so it survives the login (issue #143).
    pub link: String,
    /// Opens the flow's start form in flowy; `None` while it has no version
    /// or is only documented. flowy checks there whether the reader may start it.
    pub start_link: Option<String>,
    /// Only documented, never started (issue #153).
    pub documentation_only: bool,
    pub shown: Shown,
    /// `öffentlich` or `gesperrt`.
    pub visibility: &'static str,
    pub description: String,
    pub owner_role: Option<String>,
    /// Every role that takes part in the newest version: who starts it and
    /// who does its tasks, in reading order (issue #156).
    pub roles: Vec<String>,
    pub tags: Vec<String>,
    pub version: Option<VersionFacts>,
    /// How long completed cases took on average, in working days (issue #145).
    pub average_days: Option<f64>,
    pub steps: Vec<Step>,
    pub fields: Vec<FieldUse>,
    /// The drawing of the newest version, if the editor sent one.
    pub diagram: Option<String>,
    /// The newest version's BPMN as deployed, for tools and programs to read
    /// (ADR 21); only of public flows, without the keys of secret flows it calls.
    pub bpmn: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VersionFacts {
    pub number: i32,
    /// `YYYY-MM-DD`.
    pub date: String,
    /// The longest way in working days, if any task has a duration.
    pub throughput_days: Option<f64>,
}

/// One step of the flow in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub title: String,
    /// Who does it, e.g. a role or "die Person, die den Vorgang startet".
    pub who: Option<String>,
    /// Short facts, e.g. "2 Arbeitstage", "erfasst: Beginn (Pflicht)".
    pub details: Vec<String>,
    /// For decisions: the label of each way and the step it leads to.
    pub ways: Vec<(String, String)>,
}

/// A data field and how the tasks use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldUse {
    pub label: String,
    /// German name of the type, e.g. "Datum".
    pub kind: &'static str,
    /// Task title and what it does with the field, e.g. "erfasst (Pflicht)".
    pub uses: Vec<(String, String)>,
}

/// What the builder needs besides the flow itself.
pub struct Context<'a> {
    pub public_url: &'a str,
    pub role_names: &'a BTreeMap<String, String>,
    /// Names of the public and locked flows, by key and by id; secret ones are missing.
    pub flow_names: &'a BTreeMap<String, String>,
    /// The language the documentation is written in (issue #78).
    pub language: Language,
}

/// The documentation of `flow` as `shown` allows. A flow without a version,
/// or whose BPMN cannot be read, has no steps.
pub fn build(
    flow: &Flow,
    shown: Shown,
    deployment: Option<&Deployment>,
    diagram: Option<String>,
    context: &Context<'_>,
) -> FlowDoc {
    let base = name_only(flow, shown, context);
    if shown == Shown::NameOnly {
        return base;
    }
    let model = deployment.and_then(|deployment| flowy_bpmn_model::parse(&deployment.xml).ok());
    let (steps, fields, roles) = match (&model, deployment) {
        (Some(model), Some(deployment)) => (
            steps(model, deployment, flow.run_times.as_ref(), context),
            field_uses(model, deployment, context.language),
            roles(model, context),
        ),
        _ => (Vec::new(), Vec::new(), Vec::new()),
    };
    FlowDoc {
        description: flow.description.clone(),
        owner_role: flow.owner_role.as_ref().map(|key| role_name(key, context)),
        roles,
        tags: flow.tags.clone(),
        version: flow.latest_version.as_ref().map(|version| VersionFacts {
            number: version.number,
            date: version.created_at.date().to_string(),
            throughput_days: version.throughput.map(|throughput| throughput.days),
        }),
        average_days: flow
            .run_times
            .as_ref()
            .and_then(|times| times.instances)
            .map(|average| average.days),
        steps,
        fields,
        diagram,
        // Secret flows it calls stay unnamed, as everywhere in the documentation.
        bpmn: deployment.and_then(|deployment| {
            process_key::without_hidden_calls(&deployment.xml, |key| {
                context.flow_names.contains_key(key)
            })
        }),
        ..base
    }
}

/// What even a locked flow shows: its name, that it is locked, and where it is.
fn name_only(flow: &Flow, shown: Shown, context: &Context<'_>) -> FlowDoc {
    FlowDoc {
        id: flow.id,
        key: flow.key.clone(),
        name: flow.name.clone(),
        link: format!("{}/?flow={}", context.public_url, flow.id),
        // A flow only documented is never started (issue #153).
        start_link: flow
            .latest_version
            .as_ref()
            .filter(|_| !flow.documentation_only)
            .map(|_| format!("{}/?flow={}&start=1", context.public_url, flow.id)),
        documentation_only: flow.documentation_only,
        shown,
        visibility: words::visibility(context.language, shown == Shown::Full),
        description: String::new(),
        owner_role: None,
        roles: Vec::new(),
        tags: Vec::new(),
        version: None,
        average_days: None,
        steps: Vec::new(),
        fields: Vec::new(),
        diagram: None,
        bpmn: None,
    }
}

/// The nodes in the order a reader follows them: from the start along the
/// sequence flows, each once.
fn in_reading_order(model: &ProcessModel) -> Vec<&Node> {
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([model.start_event().id.as_str()]);
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(node) = model.node(id) {
            order.push(node);
        }
        queue.extend(model.outgoing(id).map(|flow| flow.target.as_str()));
    }
    // Anything not reachable from the start still belongs to the flow.
    order.extend(
        model
            .nodes
            .iter()
            .filter(|node| !seen.contains(node.id.as_str())),
    );
    order
}

fn steps(
    model: &ProcessModel,
    deployment: &Deployment,
    run_times: Option<&RunTimes>,
    context: &Context<'_>,
) -> Vec<Step> {
    let labels: BTreeMap<&str, &str> = deployment
        .data_fields
        .iter()
        .map(|field| (field.key.as_str(), field.label.as_str()))
        .collect();
    in_reading_order(model)
        .into_iter()
        .map(|node| Step {
            title: title(node, context.language),
            who: who(node, context),
            details: details(model, node, deployment, &labels, context)
                .into_iter()
                .chain(task_average(node, run_times, context.language))
                .collect(),
            ways: if node.kind == NodeKind::ExclusiveGateway {
                model
                    .outgoing(&node.id)
                    .map(|flow| {
                        let label = flow
                            .name
                            .clone()
                            .unwrap_or_else(|| words::unnamed_way(context.language).to_owned());
                        let target = model.node(&flow.target).map_or_else(
                            || flow.target.clone(),
                            |node| title(node, context.language),
                        );
                        (label, target)
                    })
                    .collect()
            } else {
                Vec::new()
            },
        })
        .collect()
}

/// How long a task or call task really took (issue #145).
fn task_average(node: &Node, run_times: Option<&RunTimes>, language: Language) -> Option<String> {
    matches!(node.kind, NodeKind::UserTask | NodeKind::Call)
        .then(|| run_times?.tasks.get(&node.id))
        .flatten()
        .map(|average| words::average(language, average.days, average.hours))
}

/// The node's name, or what it is.
fn title(node: &Node, language: Language) -> String {
    node.name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| words::kind_title(language, node.kind))
        .to_owned()
}

fn who(node: &Node, context: &Context<'_>) -> Option<String> {
    let language = context.language;
    match node.kind {
        NodeKind::UserTask | NodeKind::Call => {
            Some(match (&node.performer, node.role.as_deref()) {
                (Some(Performer::CreatorSupervisor), _) => {
                    words::supervisor_of_starter(language).to_owned()
                }
                (None, Some(role)) if role != flowy_runtime::EVERYONE_ROLE => {
                    role_name(role, context)
                }
                _ => words::starter(language).to_owned(),
            })
        }
        NodeKind::Automatic => Some(words::flowy_automatic(language).to_owned()),
        _ => None,
    }
}

fn details(
    model: &ProcessModel,
    node: &Node,
    deployment: &Deployment,
    labels: &BTreeMap<&str, &str>,
    context: &Context<'_>,
) -> Vec<String> {
    let mut details = kind_details(model, node, deployment, context);
    details.extend(data_details(node, labels, context.language));
    details
}

/// What a node of its kind does, in words.
fn kind_details(
    model: &ProcessModel,
    node: &Node,
    deployment: &Deployment,
    context: &Context<'_>,
) -> Vec<String> {
    let language = context.language;
    match node.kind {
        NodeKind::Automatic => {
            let action = node.automation.as_ref().map(|automation| match automation {
                Automation::Mail(_) => "mail",
                Automation::Webhook(_) => "webhook",
                Automation::Document(_) => "document",
            });
            vec![words::automation(language, action).to_owned()]
        }
        NodeKind::Call => call_details(node, deployment, context),
        NodeKind::UserTask => node
            .duration
            .map(|duration| words::duration(language, duration))
            .into_iter()
            .collect(),
        kind => {
            let splits = model.outgoing(&node.id).count() > 1;
            words::node_line(language, kind, splits)
                .map(str::to_owned)
                .into_iter()
                .collect()
        }
    }
}

/// Which flow a call task starts and how long it takes.
fn call_details(node: &Node, deployment: &Deployment, context: &Context<'_>) -> Vec<String> {
    let mut details = Vec::new();
    if let Some(call) = &node.call {
        let key = match &call.process {
            CalledFlow::Key(key) => key.clone(),
            CalledFlow::Id(id) => id.to_string(),
        };
        // Only flows that may be known are named; a secret one stays unnamed,
        // since even its key is formed from its name.
        details.push(words::starts_flow(
            context.language,
            context.flow_names.get(&key).map(String::as_str),
        ));
    }
    details.extend(
        deployment
            .call_days
            .get(&node.id)
            .map(|days| words::working_days(context.language, *days)),
    );
    details
}

/// Which data fields a task enters and shows.
fn data_details(node: &Node, labels: &BTreeMap<&str, &str>, language: Language) -> Vec<String> {
    let used = |data_use: DataUse| -> Vec<String> {
        node.data
            .iter()
            .filter(|data| data.data_use == data_use)
            .map(|data| {
                let label = labels
                    .get(data.field.as_str())
                    .copied()
                    .unwrap_or(&data.field);
                if data.required {
                    words::required(language, label)
                } else {
                    label.to_owned()
                }
            })
            .collect()
    };
    [DataUse::Enter, DataUse::Show]
        .into_iter()
        .filter_map(|data_use| {
            let fields = used(data_use);
            (!fields.is_empty()).then(|| {
                words::fields_of_task(language, data_use == DataUse::Enter, &fields.join(", "))
            })
        })
        .collect()
}

/// Every data field of the version with the tasks that use it, in the order
/// the flow first uses them.
fn field_uses(model: &ProcessModel, deployment: &Deployment, language: Language) -> Vec<FieldUse> {
    let mut uses: Vec<FieldUse> = Vec::new();
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    for node in in_reading_order(model) {
        for data in &node.data {
            let Some(field) = deployment
                .data_fields
                .iter()
                .find(|field| field.key == data.field)
            else {
                continue;
            };
            let position = *index.entry(field.key.as_str()).or_insert_with(|| {
                uses.push(FieldUse {
                    label: field.label.clone(),
                    kind: words::field_kind(language, field.field_type),
                    uses: Vec::new(),
                });
                uses.len() - 1
            });
            let what = words::field_use(language, data.data_use == DataUse::Enter, data.required);
            uses[position]
                .uses
                .push((title(node, language), what.to_owned()));
        }
    }
    uses
}

/// Who takes part: the role of the start lane, then whoever does the tasks
/// and call tasks, each once. The supervisor of whoever starts the case is
/// "Vorgesetzter", the lane of everyone "Jeder" (issue #159).
fn roles(model: &ProcessModel, context: &Context<'_>) -> Vec<String> {
    let language = context.language;
    let starter = role_name(model.start_role(), context);
    let doers = in_reading_order(model)
        .into_iter()
        .filter(|node| matches!(node.kind, NodeKind::UserTask | NodeKind::Call))
        .map(|node| match (&node.performer, node.role.as_deref()) {
            (Some(Performer::CreatorSupervisor), _) => words::supervisor_role(language).to_owned(),
            (None, Some(role)) if role != flowy_runtime::EVERYONE_ROLE => role_name(role, context),
            // Tasks in the lane of everyone belong to whoever starts (ADR 12), shown as that lane.
            _ => words::everyone(language).to_owned(),
        });
    let mut roles: Vec<String> = Vec::new();
    for role in std::iter::once(starter).chain(doers) {
        if !roles.contains(&role) {
            roles.push(role);
        }
    }
    roles
}

fn role_name(key: &str, context: &Context<'_>) -> String {
    if key == flowy_runtime::EVERYONE_ROLE {
        return words::everyone(context.language).to_owned();
    }
    context
        .role_names
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::LatestVersion;
    use flowy_bpmn_model::durations::Throughput;
    use flowy_bpmn_model::fields::{DataField, FieldType};

    const LEAVE: &str = include_str!("../../../../e2e/leave.bpmn");

    fn flow(visibility: &str) -> Flow {
        Flow {
            id: Uuid::nil(),
            key: "urlaub".to_owned(),
            name: "Urlaubsantrag".to_owned(),
            visibility: visibility.to_owned(),
            description: "Für alle Urlaube.".to_owned(),
            owner_role: Some("antragsteller".to_owned()),
            tags: vec!["Personal".to_owned()],
            latest_version: Some(LatestVersion {
                number: 3,
                created_at: time::OffsetDateTime::from_unix_timestamp(1_797_327_000).unwrap(),
                throughput: Some(Throughput {
                    days: 5.0,
                    without: 0,
                }),
                has_diagram: true,
            }),
            run_times: None,
            documentation_only: false,
            revision: "r1".to_owned(),
        }
    }

    fn deployment() -> Deployment {
        let xml = LEAVE
            .replace(
                r#"<bpmn:userTask id="Review" name="Review request" />"#,
                r#"<bpmn:userTask id="Review" name="Review request" flowy:duration="2"><bpmn:extensionElements><flowy:data field="beginn" use="show" /></bpmn:extensionElements></bpmn:userTask>"#,
            )
            .replace(
                r#"<bpmn:userTask id="Request" name="Antrag stellen" flowy:element="antrag-stellen" />"#,
                r#"<bpmn:userTask id="Request" name="Antrag stellen" flowy:element="antrag-stellen"><bpmn:extensionElements><flowy:data field="beginn" required="true" /></bpmn:extensionElements></bpmn:userTask>"#,
            );
        Deployment {
            xml,
            data_fields: vec![DataField {
                key: "beginn".to_owned(),
                label: "Erster Urlaubstag".to_owned(),
                field_type: FieldType::Date,
                options: Vec::new(),
            }],
            call_days: BTreeMap::new(),
        }
    }

    fn context<'a>(
        roles: &'a BTreeMap<String, String>,
        flows: &'a BTreeMap<String, String>,
    ) -> Context<'a> {
        Context {
            public_url: "https://flowy.example.com",
            role_names: roles,
            flow_names: flows,
            language: Language::De,
        }
    }

    #[test]
    fn public_flows_are_documented_in_full() {
        let roles = BTreeMap::from([("antragsteller".to_owned(), "Mitarbeitende".to_owned())]);
        let flows = BTreeMap::new();
        let doc = build(
            &flow("public"),
            Shown::Full,
            Some(&deployment()),
            Some("<svg/>".to_owned()),
            &context(&roles, &flows),
        );
        assert_eq!(
            doc.link,
            "https://flowy.example.com/?flow=00000000-0000-0000-0000-000000000000"
        );
        assert_eq!(
            doc.start_link.as_deref(),
            Some("https://flowy.example.com/?flow=00000000-0000-0000-0000-000000000000&start=1")
        );
        assert_eq!(doc.visibility, "öffentlich");
        assert_eq!(doc.owner_role.as_deref(), Some("Mitarbeitende"));
        assert_eq!(doc.roles, ["Mitarbeitende", "Vorgesetzter"]);
        assert_eq!(
            doc.version,
            Some(VersionFacts {
                number: 3,
                date: "2026-12-15".to_owned(),
                throughput_days: Some(5.0)
            })
        );
        assert_eq!(doc.diagram.as_deref(), Some("<svg/>"));

        let titles: Vec<&str> = doc.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(titles[0], "Holiday wanted", "{titles:?}");
        assert_eq!(titles[1], "Antrag stellen");
        let request = &doc.steps[1];
        assert_eq!(request.who.as_deref(), Some("Mitarbeitende"));
        assert_eq!(request.details, ["erfasst: Erster Urlaubstag (Pflicht)"]);
        let review = doc
            .steps
            .iter()
            .find(|step| step.title == "Review request")
            .unwrap();
        assert_eq!(
            review.who.as_deref(),
            Some("die vorgesetzte Person dessen, der den Vorgang startet")
        );
        assert_eq!(
            review.details,
            ["2 Arbeitstage", "zeigt: Erster Urlaubstag"]
        );
        let decision = doc
            .steps
            .iter()
            .find(|step| step.title == "Approved?")
            .unwrap();
        let ways: Vec<&str> = decision
            .ways
            .iter()
            .map(|(label, _)| label.as_str())
            .collect();
        assert_eq!(ways, ["no", "yes"]);
    }

    #[test]
    fn data_fields_are_listed_with_the_tasks_that_use_them() {
        let roles = BTreeMap::new();
        let flows = BTreeMap::new();
        let doc = build(
            &flow("public"),
            Shown::Full,
            Some(&deployment()),
            None,
            &context(&roles, &flows),
        );
        assert_eq!(doc.fields.len(), 1);
        assert_eq!(doc.fields[0].label, "Erster Urlaubstag");
        assert_eq!(doc.fields[0].kind, "Datum");
        assert_eq!(
            doc.fields[0].uses,
            [
                ("Antrag stellen".to_owned(), "erfasst (Pflicht)".to_owned()),
                ("Review request".to_owned(), "zeigt".to_owned()),
            ]
        );
    }

    #[test]
    fn documentation_is_written_in_the_language_of_the_export() {
        let roles = BTreeMap::new();
        let flows = BTreeMap::new();
        let context = Context {
            language: Language::En,
            ..context(&roles, &flows)
        };
        let doc = build(
            &flow("public"),
            Shown::Full,
            Some(&deployment()),
            None,
            &context,
        );
        assert_eq!(doc.visibility, "public");
        let review = doc
            .steps
            .iter()
            .find(|step| step.title == "Review request")
            .unwrap();
        assert_eq!(
            review.who.as_deref(),
            Some("the supervisor of whoever starts the case")
        );
        assert_eq!(
            review.details,
            ["2 working days", "shows: Erster Urlaubstag"]
        );
        assert_eq!(
            doc.fields[0].kind, "Date",
            "names people gave stay as written"
        );
        assert_eq!(doc.fields[0].uses[0].1, "enters (required)");
    }

    #[test]
    fn locked_flows_show_only_their_name_and_secret_ones_nothing() {
        let roles = BTreeMap::new();
        let flows = BTreeMap::new();
        let doc = build(
            &flow("locked"),
            Shown::NameOnly,
            Some(&deployment()),
            Some("<svg/>".to_owned()),
            &context(&roles, &flows),
        );
        assert_eq!(doc.name, "Urlaubsantrag");
        assert_eq!(doc.visibility, "gesperrt");
        assert!(doc.description.is_empty() && doc.steps.is_empty() && doc.fields.is_empty());
        assert_eq!(
            (doc.owner_role, doc.version, doc.diagram),
            (None, None, None)
        );
        assert_eq!(doc.tags, Vec::<String>::new());
        assert_eq!(doc.roles, Vec::<String>::new());

        assert_eq!(Shown::of("public"), Some(Shown::Full));
        assert_eq!(Shown::of("locked"), Some(Shown::NameOnly));
        assert_eq!(Shown::of("secret"), None);
    }

    #[test]
    fn roles_name_who_starts_and_who_does_the_tasks_once_each() {
        let roles = BTreeMap::from([("antragsteller".to_owned(), "Mitarbeitende".to_owned())]);
        let flows = BTreeMap::new();
        // Everyone starts, so the first task belongs to whoever starts (ADR 12).
        let xml = LEAVE
            .replace(r#"flowy:role="antragsteller""#, r#"flowy:role="everyone""#)
            .replace(
                r#"flowy:performer="creator-supervisor""#,
                r#"flowy:role="antragsteller""#,
            );
        let open = Deployment {
            xml,
            ..deployment()
        };
        let doc = build(
            &flow("public"),
            Shown::Full,
            Some(&open),
            None,
            &context(&roles, &flows),
        );
        assert_eq!(doc.roles, ["Jeder", "Mitarbeitende"]);

        let english = Context {
            language: Language::En,
            ..context(&roles, &flows)
        };
        let doc = build(
            &flow("public"),
            Shown::Full,
            Some(&deployment()),
            None,
            &english,
        );
        assert_eq!(doc.roles, ["Mitarbeitende", "Supervisor"]);
    }

    /// The leave flow with averages for the flow, two tasks and, wrongly, its start.
    fn timed_flow() -> Flow {
        use crate::sources::{Average, RunTimes};
        let average = |days: f64, count| Average {
            days,
            hours: days * 8.0,
            count,
        };
        Flow {
            run_times: Some(RunTimes {
                instances: Some(average(3.5, 12)),
                tasks: [
                    ("Review".to_owned(), average(1.5, 14)),
                    ("Request".to_owned(), average(1.0, 12)),
                    ("Start".to_owned(), average(9.0, 1)),
                ]
                .into(),
            }),
            ..flow("public")
        }
    }

    fn last_detail(doc: &FlowDoc, title: &str) -> Option<String> {
        let step = doc.steps.iter().find(|step| step.title == title)?;
        step.details.last().cloned()
    }

    #[test]
    fn steps_tell_how_long_tasks_really_took() {
        let (roles, flows) = (BTreeMap::new(), BTreeMap::new());
        let context = context(&roles, &flows);
        let doc = build(
            &timed_flow(),
            Shown::Full,
            Some(&deployment()),
            None,
            &context,
        );
        assert_eq!(doc.average_days, Some(3.5));
        assert_eq!(
            last_detail(&doc, "Review request").as_deref(),
            Some("im Schnitt 1,5 Arbeitstage")
        );
        assert_eq!(
            last_detail(&doc, "Antrag stellen").as_deref(),
            Some("im Schnitt 1 Arbeitstag")
        );
        assert_eq!(
            last_detail(&doc, "Holiday wanted").as_deref(),
            Some("Hier beginnt der Vorgang."),
            "only tasks"
        );
        assert_eq!(
            words::average(Language::De, 0.4, 3.0),
            "im Schnitt 3 Stunden",
            "below a working day in hours (issue #152)"
        );
    }

    #[test]
    fn durations_read_as_written_in_quarters_or_hours() {
        use flowy_bpmn_model::durations::Duration;
        assert_eq!(
            words::duration(Language::De, Duration::Quarters(6)),
            "1,5 Arbeitstage"
        );
        assert_eq!(
            words::duration(Language::De, Duration::Quarters(1)),
            "0,25 Arbeitstage"
        );
        assert_eq!(
            words::duration(Language::De, Duration::Quarters(4)),
            "1 Arbeitstag"
        );
        assert_eq!(
            words::duration(Language::De, Duration::Hours(1)),
            "1 Stunde"
        );
        assert_eq!(words::duration(Language::En, Duration::Hours(4)), "4 hours");
        assert_eq!(words::working_days(Language::En, 2.25), "2.25 working days");
        assert_eq!(
            words::average(Language::En, 1.25, 10.0),
            "on average 1.3 working days"
        );
    }

    #[test]
    fn flows_only_documented_get_no_start_link() {
        let (roles, flows) = (BTreeMap::new(), BTreeMap::new());
        let only = Flow {
            documentation_only: true,
            ..flow("public")
        };
        let doc = build(
            &only,
            Shown::Full,
            Some(&deployment()),
            None,
            &context(&roles, &flows),
        );
        assert!(doc.documentation_only);
        assert_eq!(doc.start_link, None, "issue #153");
        let started = build(
            &flow("public"),
            Shown::Full,
            Some(&deployment()),
            None,
            &context(&roles, &flows),
        );
        assert!(started.start_link.is_some());
    }

    #[test]
    fn averages_follow_the_language_and_stay_off_locked_flows() {
        let (roles, flows) = (BTreeMap::new(), BTreeMap::new());
        let english = Context {
            language: Language::En,
            ..context(&roles, &flows)
        };
        let doc = build(
            &timed_flow(),
            Shown::Full,
            Some(&deployment()),
            None,
            &english,
        );
        assert_eq!(
            last_detail(&doc, "Review request").as_deref(),
            Some("on average 1.5 working days")
        );
        let locked = build(
            &timed_flow(),
            Shown::NameOnly,
            Some(&deployment()),
            None,
            &english,
        );
        assert_eq!(
            locked.average_days, None,
            "a locked flow shows only its name"
        );
    }

    #[test]
    fn called_flows_are_named_only_if_they_may_be_known() {
        let roles = BTreeMap::new();
        let mut deployment = deployment();
        deployment.xml = deployment.xml.replace(
            r#"<bpmn:userTask id="Calendar" name="Enter in team calendar" />"#,
            r#"<bpmn:callActivity id="Calendar" name="Kalender" calledElement="geheim" />"#,
        );
        let known = BTreeMap::from([("geheim".to_owned(), "Geheimer Flow".to_owned())]);
        let doc = build(
            &flow("public"),
            Shown::Full,
            Some(&deployment),
            None,
            &context(&roles, &known),
        );
        let call = doc
            .steps
            .iter()
            .find(|step| step.title == "Kalender")
            .unwrap();
        assert_eq!(
            call.details[0],
            "startet den Flow „Geheimer Flow“ und wartet, bis er endet"
        );

        let unknown = BTreeMap::new();
        let doc = build(
            &flow("public"),
            Shown::Full,
            Some(&deployment),
            None,
            &context(&roles, &unknown),
        );
        let call = doc
            .steps
            .iter()
            .find(|step| step.title == "Kalender")
            .unwrap();
        assert_eq!(
            call.details[0],
            "startet einen anderen Flow und wartet, bis er endet"
        );
        assert!(
            !format!("{doc:?}").contains("geheim"),
            "the key stays inside, also in the BPMN file"
        );
        assert!(
            doc.bpmn
                .as_deref()
                .is_some_and(|xml| xml.contains("Kalender"))
        );
    }

    #[test]
    fn flows_without_a_version_have_no_steps() {
        let roles = BTreeMap::new();
        let flows = BTreeMap::new();
        let mut draft = flow("public");
        draft.latest_version = None;
        let doc = build(&draft, Shown::Full, None, None, &context(&roles, &flows));
        assert!(doc.steps.is_empty() && doc.version.is_none());
        assert_eq!(doc.description, "Für alle Urlaube.");
    }
}
