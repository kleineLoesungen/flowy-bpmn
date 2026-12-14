//! Process keys (issue #98, ADR 21): every flow has a readable id, formed from
//! its name once and never changed. It is the `id` of the BPMN `process`, so an
//! exported file names the flow the same way flowy does, and call tasks refer
//! to it with the standard `calledElement`.

use roxmltree::{Document, ParsingOptions};
use uuid::Uuid;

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
    if old == id {
        return Some(xml.to_owned());
    }
    let mut ranges: Vec<std::ops::Range<usize>> = document
        .descendants()
        .flat_map(|node| {
            node.attributes()
                .filter(move |attribute| {
                    attribute.namespace().is_none()
                        && attribute.value() == old
                        && match attribute.name() {
                            "id" => node == process,
                            "processRef" | "bpmnElement" => true,
                            _ => false,
                        }
                })
                .map(|attribute| attribute.range_value())
        })
        .collect();
    ranges.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut changed = xml.to_owned();
    for range in ranges {
        changed.replace_range(range, id);
    }
    Some(changed)
}
