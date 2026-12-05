//! Source check: the package never acts in the main world or through chromey's helpers.

#![allow(clippy::unwrap_used, reason = "a test: a failed unwrap fails it")]

use std::path::{Path, PathBuf};

/// chromey's `Page` and `Element` methods that evaluate in the page's main world, read the document
/// or find elements through it, click, move, type and scroll with chromey's own paths and timings,
/// or take a screenshot their own way.
const BANNED_METHODS: &[&str] = &[
    // Evaluation and scripts in the main world.
    "evaluate",
    "evaluate_expression",
    "evaluate_function",
    "evaluate_on_new_document",
    "add_script_to_evaluate_on_new_document",
    "add_script_to_evaluate_immediately_on_new_document",
    "expose_function",
    "execution_context",
    "secondary_execution_context",
    "frame_execution_context",
    "frame_secondary_execution_context",
    "get_title",
    "set_content",
    "set_html",
    "wait_for_selector",
    "enable_runtime",
    "enable_stealth_mode",
    "enable_stealth_mode_os",
    "enable_stealth_mode_with_agent",
    "enable_stealth_mode_with_dimiss_dialogs",
    "enable_stealth_mode_with_agent_and_dimiss_dialogs",
    "_enable_stealth_mode",
    "_enable_real_emulation",
    "hide_chrome",
    "hide_webgl_vendor",
    "hide_plugins",
    "hide_permissions",
    "hide_webdriver",
    // The document read through the main world.
    "content",
    "content_bytes",
    "content_length",
    "content_byte_length",
    "content_streaming",
    "content_bytes_streaming",
    "content_stream",
    "content_bytes_stream",
    "content_markdown",
    "content_markdown_streaming",
    "content_markdown_stream",
    "content_bytes_xml",
    "outer_html",
    "outer_html_full",
    "outer_html_bytes",
    "get_document",
    "describe_node",
    // Elements (and everything of an `Element`).
    "find_element",
    "find_elements",
    "find_xpath",
    "find_xpaths",
    "find_in_shadow_root",
    "find_element_pierced",
    "find_elements_pierced",
    "call_js_fn",
    "json_value",
    "inner_text",
    "inner_html",
    "attribute",
    "attributes",
    "iter_attributes",
    "property",
    "properties",
    "string_property",
    "scroll_into_view",
    "clickable_point",
    "bounding_box",
    "hover",
    "focus",
    // Input with chromey's own paths and timings.
    "click",
    "click_smooth",
    "click_and_hold",
    "click_and_hold_with_modifier",
    "click_with_highlight",
    "click_with_highlight_color",
    "click_with_marker",
    "click_with_modifier",
    "double_click",
    "double_click_with_modifier",
    "right_click",
    "right_click_with_modifier",
    "middle_click",
    "middle_click_with_modifier",
    "back_click",
    "forward_click",
    "mouse_down",
    "mouse_up",
    "move_mouse",
    "move_mouse_smooth",
    "click_and_drag",
    "click_and_drag_smooth",
    "click_and_drag_smooth_with_modifier",
    "click_and_drag_with_modifier",
    "drag",
    "type_str",
    "type_str_with_modifier",
    "press_key",
    "press_key_with_modifier",
    "scroll",
    "scroll_by",
    // Pictures with chromey's own preparation.
    "screenshot",
    "save_screenshot",
];

/// CDP commands the package never builds, anywhere.
const BANNED_ANYWHERE: &[&str] = &["SetCacheDisabledParams", "ScreenshotParams"];

/// Built only in `world.rs`: `Runtime.evaluate` and init scripts, each bound to the isolated world
/// there, and `Runtime.callFunctionOn`, only on an element `DOM.resolveNode` resolved into a world
/// there.
const WORLD_ONLY: &[&str] = &[
    "EvaluateParams",
    "AddScriptToEvaluateOnNewDocumentParams",
    "CallFunctionOnParams",
    "ResolveNodeParams",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The package's source files, each without its comment lines.
fn sources() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    files
        .into_iter()
        .map(|path| {
            let code = std::fs::read_to_string(&path)
                .unwrap()
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            (path, code)
        })
        .collect()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Calls of `.name(` or `.name::<` in `code`, whitespace between the parts allowed.
fn method_calls(code: &str, name: &str) -> usize {
    let squeezed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let mut count = 0;
    for (at, _) in squeezed.match_indices(name) {
        let before = squeezed[..at].chars().next_back();
        let after = &squeezed[at + name.len()..];
        if before == Some('.') && (after.starts_with('(') || after.starts_with("::<")) {
            count += 1;
        }
    }
    count
}

/// Mentions of the identifier `name` (whole word) in `code`.
fn mentions(code: &str, name: &str) -> usize {
    code.match_indices(name)
        .filter(|(at, _)| {
            let before = code[..*at].chars().next_back();
            let after = code[at + name.len()..].chars().next();
            !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
        })
        .count()
}

/// `Runtime.enable`: `EnableParams` of the `runtime` domain, imported by path or from a
/// `runtime::{...}` group.
fn runtime_enable(code: &str) -> bool {
    let squeezed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if squeezed.contains("runtime::EnableParams") {
        return true;
    }
    squeezed.match_indices("runtime::{").any(|(at, prefix)| {
        let group = &squeezed[at + prefix.len()..];
        let group = &group[..group.find('}').unwrap_or(group.len())];
        group
            .split(',')
            .any(|item| item.split("as").next() == Some("EnableParams"))
    })
}

#[test]
fn the_scan_finds_what_it_looks_for() {
    let code = "let html = page\n    .content()\n    .await;\nlet v = page.evaluate::<bool>(x);\nworld::evaluate(page, x);\nself.content_type(x);";
    assert_eq!(method_calls(code, "content"), 1);
    assert_eq!(
        method_calls(code, "evaluate"),
        1,
        "a path call is not a method call"
    );
    assert!(runtime_enable(
        "use chromey::cdp::js_protocol::runtime::{\n    EnableParams, EvaluateParams};"
    ));
    assert!(!runtime_enable(
        "use chromey::cdp::js_protocol::runtime::{EvaluateParams};"
    ));
    assert_eq!(
        mentions(
            "EvaluateParams::builder() MyEvaluateParams",
            "EvaluateParams"
        ),
        1
    );
    let files = sources();
    assert!(
        files
            .iter()
            .any(|(path, _)| path.ends_with("page/world.rs"))
    );
    assert!(
        files
            .iter()
            .any(|(path, _)| path.ends_with("page/input.rs"))
    );
}

#[test]
fn no_main_world_or_helper_calls() {
    let mut found = Vec::new();
    for (path, code) in sources() {
        for name in BANNED_METHODS {
            if method_calls(&code, name) > 0 {
                found.push(format!("{}: .{name}(", path.display()));
            }
        }
        for name in BANNED_ANYWHERE {
            if mentions(&code, name) > 0 {
                found.push(format!("{}: {name}", path.display()));
            }
        }
        if runtime_enable(&code) {
            found.push(format!("{}: Runtime.enable", path.display()));
        }
        if !path.ends_with("page/world.rs") {
            for name in WORLD_ONLY {
                if mentions(&code, name) > 0 {
                    found.push(format!("{}: {name} outside world.rs", path.display()));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn every_evaluation_and_init_script_is_bound_to_the_isolated_world() {
    let (_, world) = sources()
        .into_iter()
        .find(|(path, _)| path.ends_with("page/world.rs"))
        .unwrap();
    // One `Runtime.evaluate`, with the world's context id.
    assert_eq!(
        mentions(&world, "EvaluateParams"),
        2,
        "the import and the one builder"
    );
    assert_eq!(method_calls(&world, "context_id"), 1);
    assert_eq!(
        method_calls(&world, "world_name"),
        2,
        "the world, and the init script"
    );
    // One function called on an object, the element resolved into a world by that world's context
    // id, and called on that object alone.
    assert_eq!(
        mentions(&world, "CallFunctionOnParams"),
        2,
        "the import and the one builder"
    );
    assert_eq!(
        mentions(&world, "ResolveNodeParams"),
        2,
        "the import and the one builder"
    );
    assert_eq!(method_calls(&world, "execution_context_id"), 1);
    assert_eq!(method_calls(&world, "object_id"), 1);
    // The one exception: the main-world init script of a renderer that is no browser
    // (`page_script`), built once and called only by `Page::add_page_script`.
    assert_eq!(
        mentions(&world, "AddScriptToEvaluateOnNewDocumentParams"),
        5,
        "the import, and the type and builder of the world's init script and of the page script"
    );
    let callers: Vec<_> = sources()
        .into_iter()
        .filter(|(_, code)| mentions(code, "page_script") > 0)
        .map(|(path, code)| (path, mentions(&code, "page_script")))
        .collect();
    assert_eq!(callers.len(), 2, "{callers:?}");
    assert!(
        callers.iter().all(|(path, n)| *n == 1
            && (path.ends_with("page/world.rs") || path.ends_with("page/mod.rs"))),
        "{callers:?}"
    );
}
