//! What the exporter writes, in the language of the export (issue #78).
//! Names people gave (flows, tasks, roles, fields) stay as written.

use flowy_bpmn_model::NodeKind;
use flowy_bpmn_model::durations::Duration;
use flowy_bpmn_model::fields::FieldType;
use flowy_runtime::Language;

use Language::{De, En};

pub fn visibility(language: Language, public: bool) -> &'static str {
    match (language, public) {
        (De, true) => "öffentlich",
        (De, false) => "gesperrt",
        (En, true) => "public",
        (En, false) => "locked",
    }
}

/// What a node is, for one without a name.
pub fn kind_title(language: Language, kind: NodeKind) -> &'static str {
    match (language, kind) {
        (De | En, NodeKind::StartEvent) => "Start",
        (De, NodeKind::EndEvent) => "Ende",
        (En, NodeKind::EndEvent) => "End",
        (De, NodeKind::UserTask) => "Aufgabe",
        (En, NodeKind::UserTask) => "Task",
        (De, NodeKind::ExclusiveGateway) => "Entscheidung",
        (En, NodeKind::ExclusiveGateway) => "Decision",
        (De, NodeKind::ParallelGateway) => "Gleichzeitig",
        (En, NodeKind::ParallelGateway) => "At the same time",
        (De, NodeKind::Automatic) => "Automatische Aufgabe",
        (En, NodeKind::Automatic) => "Automatic task",
        (De, NodeKind::Call) => "Aufruf",
        (En, NodeKind::Call) => "Call",
    }
}

pub fn supervisor_of_starter(language: Language) -> &'static str {
    match language {
        De => "die vorgesetzte Person dessen, der den Vorgang startet",
        En => "the supervisor of whoever starts the case",
    }
}

pub fn starter(language: Language) -> &'static str {
    match language {
        De => "die Person, die den Vorgang startet",
        En => "whoever starts the case",
    }
}

pub fn flowy_automatic(language: Language) -> &'static str {
    match language {
        De => "flowy, automatisch",
        En => "flowy, automatically",
    }
}

pub fn everyone(language: Language) -> &'static str {
    match language {
        De => "Jeder",
        En => "Everyone",
    }
}

/// What a start, end or gateway does.
pub fn node_line(language: Language, kind: NodeKind, splits: bool) -> Option<&'static str> {
    Some(match (language, kind, splits) {
        (De, NodeKind::StartEvent, _) => "Hier beginnt der Vorgang.",
        (En, NodeKind::StartEvent, _) => "The case begins here.",
        (De, NodeKind::EndEvent, _) => "Hier endet der Vorgang.",
        (En, NodeKind::EndEvent, _) => "The case ends here.",
        (De, NodeKind::ExclusiveGateway, _) => "Wer die Aufgabe davor erledigt, wählt den Weg.",
        (En, NodeKind::ExclusiveGateway, _) => "Whoever completes the task before picks the way.",
        (De, NodeKind::ParallelGateway, true) => "Die folgenden Wege laufen gleichzeitig.",
        (En, NodeKind::ParallelGateway, true) => "The following ways run at the same time.",
        (De, NodeKind::ParallelGateway, false) => "Wartet, bis alle Wege fertig sind.",
        (En, NodeKind::ParallelGateway, false) => "Waits until all ways are done.",
        _ => return None,
    })
}

/// What an automatic task does: `mail`, `webhook`, `document` or not known.
pub fn automation(language: Language, action: Option<&str>) -> &'static str {
    match (language, action) {
        (De, Some("mail")) => "verschickt eine Mail",
        (En, Some("mail")) => "sends a mail",
        (De, Some("webhook")) => "ruft ein anderes System auf (Webhook)",
        (En, Some("webhook")) => "calls another system (webhook)",
        (De, Some("document")) => "erstellt ein Dokument",
        (En, Some("document")) => "writes a document",
        (De, _) => "läuft automatisch",
        (En, _) => "runs automatically",
    }
}

/// A call task; `None` for a flow that must stay unnamed.
pub fn starts_flow(language: Language, flow: Option<&str>) -> String {
    match (language, flow) {
        (De, Some(name)) => format!("startet den Flow „{name}“ und wartet, bis er endet"),
        (De, None) => "startet einen anderen Flow und wartet, bis er endet".to_owned(),
        (En, Some(name)) => format!("starts the flow “{name}” and waits until it ends"),
        (En, None) => "starts another flow and waits until it ends".to_owned(),
    }
}

/// A number with up to `decimals` places, in the language's way of writing it.
fn number(language: Language, value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    match language {
        De => text.replace('.', ","),
        En => text,
    }
}

fn is_one(value: f64) -> bool {
    (value - 1.0).abs() < 1e-9
}

/// Working days, in quarters or to a hundredth (issue #151).
pub fn working_days(language: Language, days: f64) -> String {
    let count = number(language, days, 2);
    match (language, is_one(days)) {
        (De, true) => "1 Arbeitstag".to_owned(),
        (De, false) => format!("{count} Arbeitstage"),
        (En, true) => "1 working day".to_owned(),
        (En, false) => format!("{count} working days"),
    }
}

/// Working hours, to a tenth (issue #151).
pub fn working_hours(language: Language, hours: f64) -> String {
    let count = number(language, hours, 1);
    match (language, is_one(hours)) {
        (De, true) => "1 Stunde".to_owned(),
        (De, false) => format!("{count} Stunden"),
        (En, true) => "1 hour".to_owned(),
        (En, false) => format!("{count} hours"),
    }
}

/// A task's planned duration as it is written in the flow.
pub fn duration(language: Language, duration: Duration) -> String {
    match duration {
        Duration::Quarters(quarters) => working_days(language, f64::from(quarters) / 4.0),
        Duration::Hours(hours) => working_hours(language, f64::from(hours)),
    }
}

/// How long a task really took on average (issues #145 and #152): in hours
/// below a working day, else in working days, each to a tenth.
pub fn average(language: Language, days: f64, hours: f64) -> String {
    let time = if days < 1.0 {
        working_hours(language, hours)
    } else {
        working_days(language, (days * 10.0).round() / 10.0)
    };
    match language {
        De => format!("im Schnitt {time}"),
        En => format!("on average {time}"),
    }
}

pub fn required(language: Language, label: &str) -> String {
    match language {
        De => format!("{label} (Pflicht)"),
        En => format!("{label} (required)"),
    }
}

/// The fields a task enters, or (`entered` false) shows.
pub fn fields_of_task(language: Language, entered: bool, fields: &str) -> String {
    match (language, entered) {
        (De, true) => format!("erfasst: {fields}"),
        (De, false) => format!("zeigt: {fields}"),
        (En, true) => format!("enters: {fields}"),
        (En, false) => format!("shows: {fields}"),
    }
}

/// What a task does with a field, for the table of data fields.
pub fn field_use(language: Language, entered: bool, required: bool) -> &'static str {
    match (language, entered, required) {
        (De, true, true) => "erfasst (Pflicht)",
        (De, true, false) => "erfasst",
        (De, false, _) => "zeigt",
        (En, true, true) => "enters (required)",
        (En, true, false) => "enters",
        (En, false, _) => "shows",
    }
}

pub fn field_kind(language: Language, kind: FieldType) -> &'static str {
    match (language, kind) {
        (_, FieldType::Text) => "Text",
        (De, FieldType::LongText) => "Langer Text",
        (En, FieldType::LongText) => "Long text",
        (De, FieldType::Number) => "Zahl",
        (En, FieldType::Number) => "Number",
        (De, FieldType::Amount) => "Betrag",
        (En, FieldType::Amount) => "Amount",
        (De, FieldType::Date) => "Datum",
        (En, FieldType::Date) => "Date",
        (De, FieldType::Choice) => "Auswahl",
        (En, FieldType::Choice) => "Choice",
        (De, FieldType::YesNo) => "Ja/Nein",
        (En, FieldType::YesNo) => "Yes/No",
    }
}

/// The columns of the Notion database, in the order of [`COLUMNS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    /// The owner role (issue #156; "Rolle" before).
    Owner,
    /// Every role that takes part (issue #156).
    Roles,
    Tags,
    Version,
    Published,
    Throughput,
    Average,
    Visibility,
    Key,
    Open,
    Start,
    DocumentationOnly,
}

/// Every column, in the order the database shows them.
pub const COLUMNS: [Column; 13] = [
    Column::Name,
    Column::Owner,
    Column::Roles,
    Column::Tags,
    Column::Version,
    Column::Published,
    Column::Throughput,
    Column::Average,
    Column::Visibility,
    Column::Key,
    Column::Open,
    Column::Start,
    Column::DocumentationOnly,
];

pub fn column(language: Language, column: Column) -> &'static str {
    match (language, column) {
        (_, Column::Name) => "Name",
        (De, Column::Owner) => "Besitzer",
        (En, Column::Owner) => "Owner",
        (De, Column::Roles) => "Rollen",
        (En, Column::Roles) => "Roles",
        (_, Column::Tags) => "Tags",
        (_, Column::Version) => "Version",
        (De, Column::Published) => "Veröffentlicht",
        (En, Column::Published) => "Deployed",
        (De, Column::Throughput) => "Durchlaufzeit (Arbeitstage)",
        (En, Column::Throughput) => "Throughput time (working days)",
        (De, Column::Average) => "Ø Laufzeit (Arbeitstage)",
        (En, Column::Average) => "Average time (working days)",
        (De, Column::Visibility) => "Sichtbarkeit",
        (En, Column::Visibility) => "Visibility",
        (De, Column::Key) => "Kennung",
        (En, Column::Key) => "Key",
        (De, Column::Open) => "In flowy öffnen",
        (En, Column::Open) => "Open in flowy",
        (De, Column::Start) => "Vorgang starten",
        (En, Column::Start) => "Start case",
        (De, Column::DocumentationOnly) => "Nur Doku",
        (En, Column::DocumentationOnly) => "Documentation only",
    }
}

/// What the owner column was called before it got its own name (issue #156).
pub fn former_owner_column(language: Language) -> &'static str {
    match language {
        De => "Rolle",
        En => "Role",
    }
}

/// The supervisor of whoever starts the case, among the roles (issue #156).
pub fn supervisor_role(language: Language) -> &'static str {
    match language {
        De => "Vorgesetzter",
        En => "Supervisor",
    }
}

/// Words on the Notion pages.
pub struct Page {
    /// Unless the target names the database itself (issue #156).
    pub database_title: &'static str,
    /// The view people see first, with the columns to work with (issues #156, #159).
    pub main_view: &'static str,
    /// The view with every column.
    pub table_view: &'static str,
    /// The database's note: before and after the link to flowy.
    pub database_note: (&'static str, &'static str),
    pub note: &'static str,
    pub start: &'static str,
    pub open: &'static str,
    pub locked: &'static str,
    pub documentation_only: &'static str,
    pub description: &'static str,
    pub no_description: &'static str,
    pub diagram: &'static str,
    pub no_diagram: &'static str,
    /// Beside the BPMN file of the newest version.
    pub bpmn_file: &'static str,
    pub steps: &'static str,
    pub not_deployed: &'static str,
    pub who: &'static str,
    pub fields: &'static str,
    pub table_head: &'static str,
}

pub fn page(language: Language) -> Page {
    match language {
        De => Page {
            database_title: "flowy – Abläufe",
            main_view: "Flows",
            table_view: "Tabelle",
            database_note: (
                "Diese Datenbank wird von flowy exportiert. Änderungen hier werden beim nächsten Export überschrieben; bearbeitet die Abläufe in ",
                ".",
            ),
            note: "Diese Seite wird von flowy exportiert. Änderungen hier werden beim nächsten Export überschrieben.",
            start: "▶ Vorgang starten",
            open: "In flowy öffnen",
            locked: "Dieser Flow ist gesperrt. Einzelheiten sieht nur, wer ihn in flowy sehen darf.",
            documentation_only: "Dieser Flow ist nur dokumentiert: In flowy startet niemand Vorgänge daraus.",
            description: "Beschreibung",
            no_description: "Noch keine Beschreibung.",
            diagram: "Diagramm",
            bpmn_file: "BPMN-Datei der neuesten Version, zum Öffnen in jedem BPMN-Werkzeug",
            no_diagram: "Noch kein Diagramm; es erscheint, sobald die neueste Version im Editor veröffentlicht oder ihr Diagramm nachgezeichnet wird.",
            steps: "Ablauf",
            not_deployed: "Der Flow ist noch nicht veröffentlicht.",
            who: "Wer",
            fields: "Datenfelder",
            table_head: "| Datenfeld | Art | Aufgabe | Verwendung |",
        },
        En => Page {
            database_title: "flowy – Flows",
            main_view: "Flows",
            table_view: "Table",
            database_note: (
                "flowy exports this database. Changes here are overwritten by the next export; edit the flows in ",
                ".",
            ),
            note: "flowy exports this page. Changes here are overwritten by the next export.",
            start: "▶ Start case",
            open: "Open in flowy",
            locked: "This flow is locked. Only those who may see it in flowy see its details.",
            documentation_only: "This flow is only documented: nobody starts cases from it in flowy.",
            description: "Description",
            no_description: "No description yet.",
            diagram: "Diagram",
            bpmn_file: "BPMN file of the newest version, to open in any BPMN tool",
            no_diagram: "No diagram yet; it appears once the newest version is deployed in the editor or its diagram is drawn.",
            steps: "Steps",
            not_deployed: "The flow is not deployed yet.",
            who: "Who",
            fields: "Data fields",
            table_head: "| Data field | Kind | Task | Use |",
        },
    }
}

/// A way out of a decision people did not name.
pub fn unnamed_way(language: Language) -> &'static str {
    match language {
        De => "ohne Bezeichnung",
        En => "unnamed",
    }
}

/// A way out of a decision and the step it leads to.
pub fn way(language: Language, label: &str, target: &str) -> String {
    match language {
        De => format!("Weg „{label}“ führt zu: {target}"),
        En => format!("Way “{label}” leads to: {target}"),
    }
}
