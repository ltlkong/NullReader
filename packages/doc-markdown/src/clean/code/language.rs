//! The language a code block is in, for its fence's info string
//! (```` ```rust ````): named by the markup that holds the code (a `lang`
//! attribute, a `language-rust` class), else, for the code a page draws line
//! by line and a textarea of code (viewers.rs), by the extension of the file
//! the page's address names (`…/blob/main/package.json`): the file a code
//! host shows. A `<pre>` takes no language from the address: a page's
//! address names the page (`post.html`), not the code it quotes.

use std::sync::LazyLock;

use ego_tree::NodeRef;
use regex::Regex;
use scraper::Node;
use scraper::node::Element;
use url::Url;

use crate::read::elements::html_tag;

/// The class prefixes pages and highlighters name a language with.
static LANGUAGE_CLASS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|\s)(?:language|lang|highlight-source|highlight-text|brush:?|prettyprint)[-_ ]([A-Za-z0-9_+#.-]+)")
        .expect("a pattern")
});

/// How many elements up from a `<pre>` a wrapper naming its language may stand.
const WRAPPER_MOST_LEVELS: usize = 2;

/// A file's extension at the end of an address's path.
static EXTENSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.([A-Za-z0-9]+)$").expect("a pattern"));

/// The language a `<pre>` names.
pub(super) fn language_of_pre(pre: NodeRef<'_, Node>) -> Option<String> {
    if let Some(language) = language_of_element(pre.value().as_element()?) {
        return Some(language);
    }
    let code = pre
        .children()
        .filter_map(|child| child.value().as_element())
        .find(|child| html_tag(child) == "code");
    if let Some(language) = code.and_then(|code| language_of_class(code.attr("class"))) {
        return Some(language);
    }
    let mut wrapper = pre.parent();
    for _ in 0..WRAPPER_MOST_LEVELS {
        let Some(node) = wrapper else { break };
        if let Some(language) = node
            .value()
            .as_element()
            .and_then(|element| language_of_class(element.attr("class")))
        {
            return Some(language);
        }
        wrapper = node.parent();
    }
    None
}

/// The language an element names itself by: its `lang` attribute, else its classes.
pub(super) fn language_of_element(element: &Element) -> Option<String> {
    element
        .attr("lang")
        .and_then(language_name)
        .or_else(|| language_of_class(element.attr("class")))
}

pub(super) fn language_name(written: &str) -> Option<String> {
    let written = written.trim();
    (!written.is_empty()
        && written
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'#' | b'.' | b'-')))
    .then(|| written.to_ascii_lowercase())
}

/// The language a `class` attribute names.
pub(super) fn language_of_class(classes: Option<&str>) -> Option<String> {
    let named = LANGUAGE_CLASS.captures(classes?)?.get(1)?;
    Some(named.as_str().to_lowercase())
}

/// The language of the file an address names, by its extension.
pub(super) fn language_of_address(address: &Url) -> Option<&'static str> {
    let extension = EXTENSION.captures(address.path())?.get(1)?;
    let language = match extension.as_str().to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "jsx",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "go" => "go",
        "java" => "java",
        "kt" => "kotlin",
        "swift" => "swift",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" => "cpp",
        "cs" => "csharp",
        "rb" => "ruby",
        "php" => "php",
        "sh" | "bash" | "zsh" => "bash",
        "ps1" => "powershell",
        "lua" => "lua",
        "dart" => "dart",
        "scala" => "scala",
        "ex" | "exs" => "elixir",
        "hs" => "haskell",
        "clj" => "clojure",
        "r" => "r",
        "sql" => "sql",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" => "xml",
        "html" => "html",
        "css" => "css",
        "scss" => "scss",
        "md" => "markdown",
        "proto" => "protobuf",
        "tf" => "hcl",
        "zig" => "zig",
        "nix" => "nix",
        _ => return None,
    };
    Some(language)
}
