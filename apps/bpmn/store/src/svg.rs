//! What the Store accepts as the diagram of a version (ADR 25).
//!
//! The editor draws it, but anyone who may deploy could send any SVG, and an
//! SVG can carry scripts that would run in flowy's origin or in an export
//! target. So only plain drawings pass: known SVG elements only, no event
//! attributes and no links or `url(…)` outside the document.

/// Largest diagram accepted; drawings of big flows stay far below.
pub const MAX_SVG_BYTES: usize = 2 * 1024 * 1024;

const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// The elements a drawing may use: what bpmn-js writes and plain SVG shapes.
/// Everything else (scripts, foreign objects, style sheets, animations) is refused.
const ALLOWED: [&str; 23] = [
    "svg",
    "g",
    "defs",
    "marker",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "title",
    "desc",
    "use",
    "image",
    "clipPath",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "symbol",
];

/// The diagram as it is kept, or why it is refused (for the error message).
/// The standard SVG doctype that bpmn-js writes is dropped; any other doctype,
/// which could declare entities, is refused.
pub fn check(svg: &str) -> Result<String, String> {
    if svg.len() > MAX_SVG_BYTES {
        return Err(format!(
            "The diagram is larger than {} MB.",
            MAX_SVG_BYTES / 1024 / 1024
        ));
    }
    let svg = without_standard_doctype(svg);
    check_drawing(&svg)?;
    Ok(svg)
}

/// `svg` without `<!DOCTYPE svg PUBLIC "…" "…">`, if that is all its doctype says.
fn without_standard_doctype(svg: &str) -> String {
    let Some(start) = svg.find("<!DOCTYPE") else {
        return svg.to_owned();
    };
    let Some(length) = svg[start..].find('>') else {
        return svg.to_owned();
    };
    let end = start + length + 1;
    let doctype = &svg[start..end];
    let standard = doctype.starts_with(r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN""#)
        && !doctype.contains('[');
    if standard {
        format!(
            "{}{}",
            &svg[..start],
            svg[end..].trim_start_matches(['\r', '\n'])
        )
    } else {
        svg.to_owned()
    }
}

fn check_drawing(svg: &str) -> Result<(), String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        ..roxmltree::ParsingOptions::default()
    };
    let document = roxmltree::Document::parse_with_options(svg, options)
        .map_err(|error| format!("The diagram is not well-formed XML: {error}"))?;
    let root = document.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG_NS) {
        return Err("The diagram must be an SVG document.".to_owned());
    }
    for node in document.descendants().filter(roxmltree::Node::is_element) {
        let name = node.tag_name().name();
        if node.tag_name().namespace() != Some(SVG_NS) || !ALLOWED.contains(&name) {
            return Err(format!("The diagram must not contain <{name}>."));
        }
        for attribute in node.attributes() {
            let attribute_name = attribute.name();
            if attribute_name.len() > 2 && attribute_name[..2].eq_ignore_ascii_case("on") {
                return Err(format!(
                    "The diagram must not contain the attribute {attribute_name}."
                ));
            }
            if attribute_name == "href" && !is_local_reference(attribute.value()) {
                return Err("The diagram may only link within itself.".to_owned());
            }
            if attribute
                .value()
                .to_ascii_lowercase()
                .contains("javascript:")
            {
                return Err("The diagram must not contain javascript: addresses.".to_owned());
            }
            if !urls_are_local(attribute.value()) {
                return Err("The diagram may only refer to its own parts with url(…).".to_owned());
            }
        }
    }
    Ok(())
}

/// Whether every `url(…)` in a value, as in `marker-end: url('#marker-1')`,
/// points into the document.
fn urls_are_local(value: &str) -> bool {
    value.match_indices("url(").all(|(at, _)| {
        value[at + 4..]
            .trim_start_matches([' ', '\'', '"'])
            .starts_with('#')
    })
}

/// `#marker-1` or an embedded raster image; nothing that loads from elsewhere.
fn is_local_reference(value: &str) -> bool {
    let value = value.trim();
    value.starts_with('#')
        || [
            "data:image/png",
            "data:image/jpeg",
            "data:image/gif",
            "data:image/webp",
        ]
        .iter()
        .any(|prefix| value.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="200" height="80" viewBox="0 0 200 80">
  <defs><marker id="sequenceflow-end"><path d="M 1 5 L 11 10 L 1 15 Z" style="fill: black"/></marker></defs>
  <g class="djs-group"><rect x="10" y="10" width="100" height="60" rx="10" style="stroke: black; fill: white"/>
  <text style="font-family: Arial; font-size: 12px"><tspan x="20" y="40">Antrag prüfen</tspan></text>
  <use xlink:href="#sequenceflow-end"/><path d="M 0 0 L 9 9" style="marker-end: url('#sequenceflow-end')"/></g>
</svg>"##;

    #[test]
    fn plain_drawings_from_the_editor_pass() {
        assert_eq!(check(PLAIN).as_deref(), Ok(PLAIN));
    }

    #[test]
    fn the_standard_doctype_of_bpmn_js_is_dropped() {
        let doctype = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#;
        let with_doctype = PLAIN.replacen("?>\n", &format!("?>\n{doctype}\n"), 1);
        assert_eq!(check(&with_doctype).as_deref(), Ok(PLAIN));
        let with_entities = with_doctype.replace(r#".dtd">"#, r#".dtd" [<!ENTITY x "y">]>"#);
        assert!(check(&with_entities).is_err());
    }

    #[test]
    fn anything_that_runs_or_loads_is_refused() {
        let cases = [
            r#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><SCRIPT>alert(1)</SCRIPT></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"/>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><rect ONCLICK="x"/></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><foreignObject><div/></foreignObject></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:x="http://www.w3.org/1999/xlink"><image x:href="https://evil.example/x.png"/></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><a href="javascript:alert(1)"><text>x</text></a></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><set attributeName="href" to="javascript:alert(1)"/></svg>"#,
            r#"<!DOCTYPE svg [<!ENTITY x "y">]><svg xmlns="http://www.w3.org/2000/svg"/>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><style>rect { fill: url(https://evil.example/x) }</style></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><rect style="fill: url( 'https://evil.example/x')"/></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><animate attributeName="x"/></svg>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg"><x:div xmlns:x="http://www.w3.org/1999/xhtml"/></svg>"#,
            r#"<html xmlns="http://www.w3.org/1999/xhtml"/>"#,
            "kein xml",
        ];
        for svg in cases {
            assert!(check(svg).is_err(), "should be refused: {svg}");
        }
    }

    #[test]
    fn embedded_raster_images_and_size_limit() {
        let embedded = r#"<svg xmlns="http://www.w3.org/2000/svg"><image href="data:image/png;base64,AAAA"/></svg>"#;
        assert!(check(embedded).is_ok());
        let svg_in_svg = r#"<svg xmlns="http://www.w3.org/2000/svg"><image href="data:image/svg+xml;base64,AAAA"/></svg>"#;
        assert!(check(svg_in_svg).is_err());
        let huge = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg"><!--{}--></svg>"#,
            "x".repeat(MAX_SVG_BYTES)
        );
        assert!(check(&huge).unwrap_err().contains("larger"));
    }
}
