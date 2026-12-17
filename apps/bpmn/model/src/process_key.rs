//! Process keys (issue #98, ADR 21): every flow has a readable id, formed from
//! its name once and never changed. It is the `id` of the BPMN `process`, so an
//! exported file names the flow the same way flowy does, and call tasks refer
//! to it with the standard `calledElement`.

use roxmltree::{Document, ParsingOptions};
use uuid::Uuid;

use crate::FLOWY_NS;
use crate::read::is_bpmn;

/// Longest key formed from a name; a number may still be added to it.
const MAX_KEY_CHARS: usize = 60;

/// The key a flow called `name` gets, before making it unique: lower case
/// letters, digits and hyphens, umlauts spelled out ("Urlaubsantrag stellen"
/// → `urlaubsantrag-stellen`). A key is a valid BPMN id (an XML name) and never
/// looks like a Store id, so a reference always says which of the two it is.
#[must_use]
pub fn process_key(name: &str) -> String {
    let mut key = String::new();
    for character in name.trim().to_lowercase().chars() {
        let spelled = match character {
            'ä' => "ae",
            'ö' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            'a'..='z' | '0'..='9' => {
                key.push(character);
                continue;
            }
            _ => "-",
        };
        if spelled == "-" && (key.is_empty() || key.ends_with('-')) {
            continue;
        }
        key.push_str(spelled);
    }
    let mut key: String = key.chars().take(MAX_KEY_CHARS).collect();
    while key.ends_with('-') {
        key.pop();
    }
    if key.is_empty() {
        "flow".to_owned()
    } else if key.starts_with(|first: char| first.is_ascii_digit()) || Uuid::parse_str(&key).is_ok()
    {
        format!("flow-{key}")
    } else {
        key
    }
}

/// Whether `key` could have come from [`process_key`] (with a number added).
#[must_use]
pub fn is_process_key(key: &str) -> bool {
    key.starts_with(|first: char| first.is_ascii_lowercase())
        && key.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        && Uuid::parse_str(key).is_err()
}

/// `xml` with `id` as the id of its only process, and the references to it
/// (`processRef` of the pool, `bpmnElement` of a diagram without pools)
/// changed along. `None` if the document cannot be read, has not exactly one
/// process, or `id` is no key; the text stays untouched otherwise.
#[must_use]
pub fn with_process_id(xml: &str, id: &str) -> Option<String> {
    with_flow(xml, id, None, None)
}

/// [`with_process_id`], and `name` as the name of the process and of its pool,
/// so the diagram is named like the flow (issue #110).
#[must_use]
pub fn with_process_id_and_name(xml: &str, id: &str, name: &str) -> Option<String> {
    with_flow(xml, id, Some(name), None)
}

/// [`with_process_id_and_name`], and whether the process can be started as
/// its standard `isExecutable` (issue #153): `false` for a flow that is only
/// documented.
#[must_use]
pub fn with_flow_identity(xml: &str, id: &str, name: &str, executable: bool) -> Option<String> {
    with_flow(xml, id, Some(name), Some(executable))
}

fn with_flow(xml: &str, id: &str, name: Option<&str>, executable: Option<bool>) -> Option<String> {
    if !is_process_key(id) {
        return None;
    }
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(xml, options).ok()?;
    let mut processes = document.descendants().filter(|node| {
        is_bpmn(*node, "process") && node.parent_element() == Some(document.root_element())
    });
    let process = processes.next()?;
    if processes.next().is_some() {
        return None;
    }
    let old = process.attribute("id")?;
    // Each edit replaces a range of the text; they never overlap.
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    if old != id {
        for node in document.descendants() {
            for attribute in node.attributes() {
                let refers = attribute.namespace().is_none()
                    && attribute.value() == old
                    && match attribute.name() {
                        "id" => node == process,
                        "processRef" | "bpmnElement" => true,
                        _ => false,
                    };
                if refers {
                    edits.push((attribute.range_value(), id.to_owned()));
                }
            }
        }
    }
    if let Some(name) = name {
        let pools = document.descendants().filter(|node| {
            is_bpmn(*node, "participant") && node.attribute("processRef") == Some(old)
        });
        for node in std::iter::once(process).chain(pools) {
            edits.extend(name_edit(node, name));
        }
    }
    if let Some(executable) = executable {
        edits.extend(attribute_edit(
            process,
            "isExecutable",
            if executable { "true" } else { "false" },
        ));
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut changed = xml.to_owned();
    for (range, text) in edits {
        changed.replace_range(range, &text);
    }
    Some(changed)
}

/// `xml` with every call task that calls the flow `id`/`key` and still bears
/// its `old` name renamed to `new` (issue #119): a call task takes the name of
/// its flow when it has none of its own (issue #84), and should follow that
/// flow's renames. Call tasks named otherwise keep their names. `None` if the
/// document cannot be read or there is nothing to change.
#[must_use]
pub fn with_calls_renamed(xml: &str, id: Uuid, key: &str, old: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(xml, options).ok()?;
    let id = id.to_string();
    let mut edits: Vec<(std::ops::Range<usize>, String)> = document
        .descendants()
        .filter(|node| {
            is_bpmn(*node, "callActivity")
                && node.attribute("name") == Some(old)
                && (node.attribute("calledElement") == Some(key)
                    || node.attribute((FLOWY_NS, "process")) == Some(id.as_str()))
        })
        .filter_map(|node| name_edit(node, new))
        .collect();
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut changed = xml.to_owned();
    for (range, text) in edits {
        changed.replace_range(range, &text);
    }
    Some(changed)
}

/// `xml` without the flows that call tasks name (`calledElement`, older
/// `flowy:process`) unless `may_show` allows them, for documentation that
/// leaves flowy: secret flows are never named there (ADR 25). The call tasks
/// stay. `None` if the document cannot be read.
#[must_use]
pub fn without_hidden_calls(xml: &str, may_show: impl Fn(&str) -> bool) -> Option<String> {
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(xml, options).ok()?;
    let mut ranges: Vec<std::ops::Range<usize>> = document
        .descendants()
        .filter(|node| is_bpmn(*node, "callActivity"))
        .flat_map(|node| node.attributes())
        .filter(|attribute| {
            let names_flow = match attribute.namespace() {
                None => attribute.name() == "calledElement",
                Some(namespace) => namespace == FLOWY_NS && attribute.name() == "process",
            };
            // `calledElement` is a qualified name; a prefix is no part of the key.
            let value = attribute.value();
            let key = value.rsplit_once(':').map_or(value, |(_, key)| key);
            names_flow && !may_show(key)
        })
        // With the space before it, so the tag stays tidy.
        .map(|attribute| attribute.range().start.saturating_sub(1)..attribute.range().end)
        .collect();
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut changed = xml.to_owned();
    for range in ranges {
        changed.replace_range(range, "");
    }
    Some(changed)
}

/// The edit that gives `node` the name, if it has another: the value of its
/// `name`, or a new `name` after its `id`.
fn name_edit(node: roxmltree::Node, name: &str) -> Option<(std::ops::Range<usize>, String)> {
    attribute_edit(node, "name", name)
}

/// The edit that gives `node` the attribute `key` with `value`, if it has
/// another: its value replaced, or the attribute added after the `id`.
fn attribute_edit(
    node: roxmltree::Node,
    key: &str,
    value: &str,
) -> Option<(std::ops::Range<usize>, String)> {
    let escaped = escape_attribute(value);
    match node.attribute_node(key) {
        Some(attribute) if attribute.value() == value => None,
        Some(attribute) => Some((attribute.range_value(), escaped)),
        None => {
            let after_id = node.attribute_node("id")?.range_value().end + 1;
            Some((after_id..after_id, format!(r#" {key}="{escaped}""#)))
        }
    }
}

fn escape_attribute(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
}
