//! Code a page draws line by line (a code host's file view) is written as one fenced block of its
//! lines, the gutter's numbers left out and the language named, by the markup or by the extension
//! of the page's address.

use crate::support::{fixture, markdown_at};

/// The address of a code host's file view of a Rust file.
const RUST_FILE: &str = "https://code.test/org/repo/blob/main/src/profiles.rs";

fn markdown_of(body: &str, url: &str) -> String {
    markdown_at(
        &format!("<!doctype html><html><body><main>{body}</main></body></html>"),
        url,
    )
}

/// Rows of code, each numbered by its id (`LC1`, ...).
fn lines(rows: &[&str]) -> String {
    rows.iter()
        .enumerate()
        .map(|(at, row)| {
            format!(
                "<div id=\"LC{}\" class=\"react-file-line\"><span class=\"pl-k\">{row}</span></div>\n",
                at + 1
            )
        })
        .collect::<Vec<_>>()
        .concat()
}

/// A gutter of `count` numbers, each numbered by its attribute.
fn numbers(count: usize) -> String {
    (1..=count)
        .map(|at| format!("<div data-line-number=\"{at}\">{at}</div>"))
        .collect::<Vec<_>>()
        .concat()
}

const CODE: [&str; 5] = ["use std::fs;", "", "fn main() {", "    run();", "}"];

const SOURCE: &str = "use std::fs;\n\nfn main() {\n    let rows = read();\n    run(rows);\n}";

#[test]
fn a_gutter_and_lines_side_by_side_are_one_block_in_the_address_language() {
    let markdown = markdown_of(
        &format!(
            "<div class=\"file\"><div class=\"gutter\">{}</div><div class=\"code\"><div>{}</div></div></div>",
            numbers(5),
            lines(&CODE)
        ),
        RUST_FILE,
    );
    assert_eq!(
        markdown,
        "```rust\nuse std::fs;\n\nfn main() {\n    run();\n}\n```"
    );
}

#[test]
fn a_table_of_number_cells_and_code_cells_is_one_block() {
    let rows = CODE
        .iter()
        .enumerate()
        .map(|(at, row)| {
            let n = at + 1;
            format!(
                "<tr><td id=\"L{n}\" class=\"blob-num\" data-line-number=\"{n}\"></td>\
                 <td id=\"LC{n}\" class=\"blob-code\">{row}</td></tr>"
            )
        })
        .collect::<Vec<_>>()
        .concat();
    let markdown = markdown_of(
        &format!("<table class=\"files\"><tbody>{rows}</tbody></table>"),
        "https://code.test/a/b/x.py",
    );
    assert_eq!(
        markdown,
        "```python\nuse std::fs;\n\nfn main() {\n    run();\n}\n```"
    );
}

#[test]
fn a_language_the_markup_names_wins_over_the_address() {
    let rows: Vec<String> = CODE
        .iter()
        .enumerate()
        .map(|(at, row)| {
            format!(
                "<div class=\"line\" lang=\"go\" id=\"LC{}\">{row}</div>",
                at + 1
            )
        })
        .collect();
    let named = markdown_of(&format!("<div>{}</div>", rows.join("\n")), RUST_FILE);
    assert!(named.starts_with("```go\n"), "{named}");
    let classed = markdown_of(
        &format!(
            "<div class=\"highlight-source-lua\"><div>{}</div></div>",
            lines(&CODE)
        ),
        RUST_FILE,
    );
    assert!(classed.starts_with("```lua\n"), "{classed}");
}

#[test]
fn a_viewer_on_a_page_whose_address_names_no_language_is_a_block_without_one() {
    let markdown = markdown_of(
        &format!("<div>{}</div>", lines(&CODE)),
        "https://code.test/org/repo/blob/main/Makefile",
    );
    assert!(markdown.starts_with("```\n"), "{markdown}");
    assert!(markdown.contains("    run();"), "{markdown}");
}

#[test]
fn words_around_the_viewer_stay_written_outside_the_block() {
    let markdown = markdown_of(
        &format!(
            "<h1>profiles.rs</h1><div class=\"gutter\">{}</div><div>{}</div>",
            numbers(5),
            lines(&CODE)
        ),
        RUST_FILE,
    );
    assert!(
        markdown.starts_with("# profiles.rs\n\n```rust\n"),
        "{markdown}"
    );
    assert!(!markdown.lines().any(|line| line == "1"), "{markdown}");
}

#[test]
fn elements_numbered_by_id_that_hold_prose_are_not_code() {
    let markdown = markdown_of(
        "<div><p id=\"section1\">First part of the story.</p><p id=\"section2\">Second part.</p>\
         <p id=\"section3\">Third part.</p></div>",
        RUST_FILE,
    );
    assert!(!markdown.contains("```"), "{markdown}");
    assert!(markdown.contains("Second part."), "{markdown}");
}

#[test]
fn line_ids_inside_a_region_of_other_content_leave_the_region_as_the_page_reads_it() {
    let prose =
        "A long explanation of this page that has nothing to do with the code lines below it. "
            .repeat(3);
    let markdown = markdown_of(
        &format!("<section><p>{prose}</p>{}</section>", lines(&CODE)),
        RUST_FILE,
    );
    assert!(!markdown.contains("```"), "{markdown}");
    assert!(markdown.contains("A long explanation"), "{markdown}");
}

#[test]
fn a_textarea_holding_the_file_beside_a_drawn_row_of_it_is_one_block() {
    let markdown = markdown_of(
        &format!(
            "<div><div class=\"rows\"><div><div>5</div><div><span>let</span> rows = read();</div></div></div>\
             <div><textarea aria-readonly=\"true\">{SOURCE}</textarea></div></div>"
        ),
        RUST_FILE,
    );
    assert_eq!(markdown, format!("```rust\n{SOURCE}\n```"));
}

/// A sticky row of the file's scope among other words of a header, and a drawn row whose number
/// holds a fold button's icon.
#[test]
fn a_sticky_scope_row_and_a_fold_button_in_a_row_number_leave_one_block() {
    let markdown = markdown_of(
        &format!(
            "<div><div><p>Code 6 lines</p><div><div>3</div><div><span>fn</span> main() {{</div></div></div>\
             <div><div>4<svg></svg></div><div><span>let</span> rows = <span>read</span><span>();</span></div></div>\
             <div><textarea aria-readonly=\"true\">{SOURCE}</textarea></div></div>"
        ),
        RUST_FILE,
    );
    assert_eq!(markdown, format!("Code 6 lines\n\n```rust\n{SOURCE}\n```"));
}

#[test]
fn a_textarea_of_the_code_a_viewer_writes_already_is_left_out() {
    let markdown = markdown_of(
        &format!(
            "<div class=\"gutter\">{}</div><div>{}</div><div><textarea>{}</textarea></div>",
            numbers(5),
            lines(&CODE),
            CODE.join("\n")
        ),
        RUST_FILE,
    );
    assert_eq!(markdown.matches("```").count(), 2, "{markdown}");
    assert_eq!(markdown.matches("fn main").count(), 1, "{markdown}");
}

#[test]
fn a_textarea_of_one_or_two_lines_is_a_form_field_not_code() {
    let markdown = markdown_of(
        "<form><textarea>Dear team,\nthanks.</textarea></form>",
        RUST_FILE,
    );
    assert!(!markdown.contains("```"), "{markdown}");
}

#[test]
fn a_textarea_on_a_page_the_address_names_as_html_carries_no_language() {
    let markdown = markdown_of(
        &format!("<textarea>{SOURCE}</textarea>"),
        "https://code.test/contact.html",
    );
    assert!(markdown.starts_with("```\n"), "{markdown}");
}

/// The file the code host's page shows.
const PACKAGE_JSON: &str = r#"{
  "name": "demoapp",
  "version": "1.0.0",
  "description": "Desktop app with an overlay, a panel and settings",
  "main": "dist/main/index.js",
  "scripts": {
    "build": "tsc && npm run copy-assets",
    "copy-assets": "cp src/overlay/index.html dist/overlay/ && cp src/overlay/overlay.css dist/overlay/ && cp src/panel/index.html dist/panel/ && cp src/panel/panel.css dist/panel/ && mkdir -p dist/settings && cp src/settings/index.html dist/settings/ && cp src/settings/settings.css dist/settings/",
    "watch": "tsc -w",
    "start": "npm run build && electron .",
    "dev": "npm run build && electron . --enable-logging",
    "package": "npm run build && npm run build:swift && electron-builder"
  },
  "author": "",
  "license": "MIT",
  "devDependencies": {
    "@types/cors": "^2.8.17",
    "@types/express": "^4.17.21",
    "@types/node": "^20.10.0",
    "electron": "^28.0.0",
    "electron-builder": "^24.9.1",
    "typescript": "^5.3.0"
  },
  "dependencies": {
    "cors": "^2.8.5",
    "express": "^4.18.2",
    "marked": "^11.0.0",
    "dotenv": "^16.4.5"
  },
  "build": {
    "appId": "com.example.demoapp",
    "productName": "DemoApp",
    "mac": {
      "category": "public.app-category.productivity",
      "target": "dmg",
      "entitlements": "build/entitlements.mac.plist",
      "entitlementsInherit": "build/entitlements.mac.plist",
      "extendInfo": {
        "ScreenUsageDescription": "Screen access is needed to draw the overlay.",
        "EventsUsageDescription": "Required for accessibility features."
      }
    },
    "files": [
      "dist/**/*",
      "assets/**/*"
    ],
    "extraResources": [
      {
        "from": "assets/helper",
        "to": "helper"
      }
    ]
  }
}"#;

/// A code host's file view, as a browser drew it.
#[test]
fn a_code_hosts_file_view_is_the_file_once_as_one_block() {
    let markdown = fixture(
        "local.test-code-viewer.html",
        "https://code.local.test/example-user/demoapp/blob/main/package.json",
    );
    let block = format!("```json\n{PACKAGE_JSON}\n```");
    assert_eq!(markdown.matches(&block).count(), 1, "{markdown}");
    assert_eq!(markdown.matches("```").count(), 2, "{markdown}");
    assert!(
        !markdown
            .lines()
            .any(|line| !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit())),
        "{markdown}"
    );
    assert_eq!(
        markdown.matches("EventsUsageDescription").count(),
        1,
        "{markdown}"
    );
    // The tooltips of the page's buttons are popovers, none of them open.
    for tooltip in [
        "Appearance settings",
        "## Collapse file tree",
        "Search this repository(forward slash) forward slash/",
        "Copy path",
        "More file actions",
        "Open commit details",
        "History",
        "Copy raw file",
        "Download raw file",
        "Open symbols panel",
        "Edit and raw actions",
    ] {
        assert!(
            !markdown.lines().any(|line| line == tooltip),
            "{tooltip}: {markdown}"
        );
    }
    assert!(markdown.contains("## History\n\n[History]("), "{markdown}");
}
