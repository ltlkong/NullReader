//! A JSON document written by its shape alone (the module's rule), its objects' keys in the order
//! the document writes them.

use serde_json::json;
use url::Url;

use crate::support::{events, read_text};
use doc_markdown::{JsonError, Writing, convert_json};

fn written(json: &str) -> String {
    let url = Url::parse("https://example.com/teas.json").expect("an address");
    convert_json(json, Some(&url), &Writing::default()).expect("a conversion that runs to its end")
}

#[test]
fn values_that_fit_on_a_line_are_a_list_of_keys() {
    assert_eq!(
        written(r#"{"name": "Tea", "organic": true, "origin": null, "price": 4}"#),
        "- **name**: Tea\n- **organic**: true\n- **origin**: null\n- **price**: 4"
    );
}

#[test]
fn an_object_is_a_section_under_its_key() {
    assert_eq!(
        written(r#"{"since": 1990, "shop": {"name": "Leaves", "open": true}}"#),
        "- **since**: 1990\n\n# shop\n\n- **name**: Leaves\n- **open**: true"
    );
}

#[test]
fn a_key_deeper_than_the_sixth_heading_is_a_bold_line() {
    assert_eq!(
        written(r#"{"a": {"b": {"c": {"d": {"e": {"f": {"g": {"h": 1}}}}}}}}"#),
        "# a\n\n## b\n\n### c\n\n#### d\n\n##### e\n\n###### f\n\n**g**\n\n- **h**: 1"
    );
}

#[test]
fn short_values_stand_on_their_keys_line_and_long_ones_are_a_list() {
    assert_eq!(
        written(r#"{"teas": ["green", "black"]}"#),
        "- **teas**: green, black"
    );
    let long: Vec<String> = (1..=30).map(|n| format!("tea number {n}")).collect();
    let list = long
        .iter()
        .map(|tea| format!("- {tea}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        written(&json!({ "teas": long }).to_string()),
        format!("# teas\n\n{list}")
    );
}

#[test]
fn an_array_of_objects_is_a_table() {
    assert_eq!(
        written(
            r#"[
                {"name": "green", "price": 4},
                {"name": "black", "origin": "Assam"}
            ]"#
        ),
        "| name | price | origin |\n| --- | --- | --- |\n| green | 4 | |\n| black | | Assam |"
    );
}

#[test]
fn a_cell_too_long_is_written_below_its_table() {
    let notes = "leaf ".repeat(70);
    let notes = notes.trim_end();
    assert_eq!(
        written(&format!(
            r#"{{"teas": [{{"name": "green", "notes": "{notes}"}}]}}"#
        )),
        format!(
            "# teas\n\n| name | notes |\n| --- | --- |\n| green | see teas 1 · notes |\n\n\
             ## teas 1 · notes\n\n{notes}"
        )
    );
}

#[test]
fn an_object_with_an_address_is_its_text_linked() {
    assert_eq!(
        written(r#"[{"page": {"url": "https://example.com/a", "text": "A page"}}]"#),
        "| page |\n| --- |\n| [A page](https://example.com/a) |"
    );
}

#[test]
fn a_web_address_is_a_link() {
    let markdown = written(r#"{"home": "https://example.com/"}"#);
    assert!(
        events(&markdown).contains(&"<a https://example.com/>".to_owned()),
        "a link in {markdown:?}"
    );
}

#[test]
fn a_text_of_several_lines_keeps_them() {
    let markdown = written(r#"{"poem": "one\ntwo"}"#);
    assert_eq!(read_text(&markdown), "poem\none\ntwo\n");
    assert!(
        events(&markdown).contains(&"hard".to_owned()),
        "a line break in {markdown:?}"
    );
}

#[test]
fn empty_values_are_none() {
    assert_eq!(written("{}"), "none");
    assert_eq!(
        written(r#"{"more": {}, "tags": []}"#),
        "- **more**: none\n- **tags**: none"
    );
}

#[test]
fn items_of_mixed_shapes_are_sections_by_their_place() {
    assert_eq!(
        written(r#"[{"name": "x", "other": {"deep": {"k": 1}}}, "y"]"#),
        "# item 1\n\n- **name**: x\n\n## other\n\n### deep\n\n- **k**: 1\n\n# item 2\n\ny"
    );
}

#[test]
fn a_conversion_told_to_stop_writes_nothing() {
    let url = Url::parse("https://example.com/teas.json").expect("an address");
    let stop = || true;
    let writing = Writing {
        stop: Some(&stop),
        ..Writing::default()
    };
    assert!(matches!(
        convert_json(r#"{"a": 1}"#, Some(&url), &writing),
        Err(JsonError::Stopped)
    ));
}

#[test]
fn keys_are_written_in_the_document_order() {
    assert_eq!(
        written(r#"{"zone": 3, "area": 1, "middle": 2}"#),
        "- **zone**: 3\n- **area**: 1\n- **middle**: 2"
    );
    assert_eq!(
        written(r#"[{"zone": 3, "area": 1}, {"middle": 2, "area": 4}]"#),
        "| zone | area | middle |\n| --- | --- | --- |\n| 3 | 1 | |\n| | 4 | 2 |"
    );
}

#[test]
fn a_document_that_does_not_parse_fails_saying_why() {
    let url = Url::parse("https://example.com/teas.json").expect("an address");
    let error = convert_json(r#"{"name": "#, Some(&url), &Writing::default()).unwrap_err();
    assert!(matches!(error, JsonError::Unread(_)), "{error:?}");
    assert_eq!(error.to_string(), "the JSON does not read");
    assert!(std::error::Error::source(&error).is_some(), "{error:?}");
}
