use serde_json::Value;

/**
 * JSON as an XML document with the root element `root`: a field is an element of its name, a
 * list's entries are `<item>`s, and a field that is null is left out. An entry that is null is
 * an empty `<item/>`, so the entries of a ride's times and values still match up.
 */
pub fn to_xml(root: &str, value: &Value) -> String {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    write_element(&mut xml, root, value, 0);
    xml
}

fn write_element(xml: &mut String, name: &str, value: &Value, depth: usize) {
    let indent = "  ".repeat(depth);
    let text = match value {
        Value::Null => {
            xml.push_str(&format!("{indent}<{name}/>\n"));
            return;
        }
        Value::Object(fields) => {
            xml.push_str(&format!("{indent}<{name}>\n"));
            for (field, value) in fields.iter().filter(|(_, value)| !value.is_null()) {
                write_element(xml, field, value, depth + 1);
            }
            xml.push_str(&format!("{indent}</{name}>\n"));
            return;
        }
        Value::Array(items) => {
            xml.push_str(&format!("{indent}<{name}>\n"));
            for item in items {
                write_element(xml, "item", item, depth + 1);
            }
            xml.push_str(&format!("{indent}</{name}>\n"));
            return;
        }
        Value::String(text) => escape(text),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
    };
    xml.push_str(&format!("{indent}<{name}>{text}</{name}>\n"));
}

/** The text with XML's own characters escaped, and without those XML can't hold at all */
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            // A reader would turn a bare one into a line feed.
            '\r' => escaped.push_str("&#13;"),
            '\t' | '\n' => escaped.push(c),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn fields_are_elements_and_entries_items() {
        let xml = to_xml(
            "ride",
            &json!({ "id": 3, "note": null, "values": [150, null], "ok": true }),
        );

        assert_eq!(
            xml,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <ride>\n  <id>3</id>\n  <ok>true</ok>\n  <values>\n    <item>150</item>\n    \
             <item/>\n  </values>\n</ride>\n"
        );
    }

    #[test]
    fn text_is_escaped_and_control_characters_dropped() {
        let xml = to_xml("name", &json!("<A & B>\u{1}"));

        assert!(xml.ends_with("<name>&lt;A &amp; B&gt;</name>\n"), "{xml}");
    }
}
