//! Code drawn line by line (a code host's file view).

use std::collections::HashSet;
use std::sync::LazyLock;

use ego_tree::NodeRef;
use regex::Regex;
use scraper::Node;
use url::Url;

use super::language::{language_name, language_of_address, language_of_class, language_of_element};
use crate::read::elements::{html_tag, written_text};
use crate::read::{IdMap, IdSet, Reading, State};
use crate::text::{collapsed, holds_words, is_blank};

/// How many numbered elements one after another make a viewer, not a coincidence of ids.
const LEAST_LINES: usize = 3;

/// The id of a numbered line.
static LINE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(l|lc|line|code-?line|ln)[-_]?([0-9]+)$").expect("a pattern")
});

/// The attributes that hold a line's number (`data-line-number="12"`).
const NUMBER_ATTRIBUTES: [&str; 4] = [
    "data-line-number",
    "data-line",
    "data-lineno",
    "data-linenumber",
];

/// The words, beside the lines and their gutter, the element they lie in may hold (a "Copy" label).
const SPARE_CHARACTERS: usize = 40;
const SPARE_SHARE: f64 = 0.1;

/// How many lines a `<textarea>`'s text needs to be code: a one- or two-line field is a form's.
const TEXTAREA_LEAST_LINES: usize = 3;

/// How many elements up from a block its repeats are looked for beside it.
const REPEAT_LEVELS: usize = 12;

/// The fewest characters (white space aside) a repeat holds: fewer repeat nothing.
const REPEAT_LEAST_CHARACTERS: usize = 8;

/// The most characters an element beside a block holds to be read through for repeats inside it.
const REPEAT_SCAN_CHARACTERS: usize = 2_000;

/// The languages an address names its page in, not code: no language for a textarea.
const PAGE_LANGUAGES: [&str; 2] = ["html", "php"];

/// The leading lines of spaces and tabs of a textarea's text.
static LEADING_BLANK_LINES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[ \t]*\r?\n)+").expect("a pattern"));

/// The page's code viewers and textareas of code.
pub(crate) struct CodeViewers {
    /// The element each block is written in place of, to its code and its language.
    blocks: IdMap<(String, Option<String>)>,
    /// What the blocks leave out: gutters, repeats of the code, a textarea a viewer writes already.
    left_out: IdSet,
}

/// What lines are numbered by: an id's name (`lc` of `LC12`), or an attribute.
#[derive(PartialEq, Eq)]
enum Numbering {
    Id(String),
    Attribute(&'static str),
}

/// An element numbered, with its number.
#[derive(Clone, Copy)]
struct Numbered<'a> {
    element: NodeRef<'a, Node>,
    number: u64,
}

/// Elements numbered one after another under one numbering, in page order.
type Run<'a> = Vec<Numbered<'a>>;

impl CodeViewers {
    /// The code viewers and textareas of code of a page at `address` (none: no address).
    pub(crate) fn find(reading: &Reading<'_>, address: Option<&Url>) -> Self {
        let hint = address.and_then(language_of_address);
        let Scanned {
            runs,
            areas,
            editors,
        } = scan(reading);
        let (gutters, lined): (Vec<Run<'_>>, Vec<Run<'_>>) =
            runs.into_iter().partition(|run| is_gutter(run));
        let mut blocks = IdMap::default();
        let mut containers = Vec::new();
        for (editor, code, language) in editors {
            blocks.insert(editor.id(), (code, Some(language)));
            containers.push(editor);
        }
        for run in &lined {
            let Some(container) = container_of(run) else {
                continue;
            };
            if blocks.contains_key(&container.id()) || !is_only_code(container, run, &gutters) {
                continue;
            }
            let code = run
                .iter()
                .map(|line| line_of(written_text(line.element)))
                .collect::<Vec<_>>()
                .join("\n");
            let language = language_of_run(run, container).or_else(|| hint.map(str::to_string));
            blocks.insert(container.id(), (code, language));
            containers.push(container);
        }
        let written: HashSet<String> = blocks.values().map(|(code, _)| collapsed(code)).collect();
        let mut left_out = IdSet::default();
        for area in areas {
            let code = text_of(area);
            if code.split('\n').count() < TEXTAREA_LEAST_LINES {
                continue;
            }
            if written.contains(&collapsed(&code)) {
                left_out.insert(area.id());
                continue;
            }
            let language = area
                .value()
                .as_element()
                .and_then(language_of_element)
                .or_else(|| hint.map(str::to_string))
                .filter(|language| !PAGE_LANGUAGES.contains(&language.as_str()));
            blocks.insert(area.id(), (code, language));
            containers.push(area);
        }
        for &container in &containers {
            let (code, _) = &blocks[&container.id()];
            repeats_beside(reading, container, code, &mut left_out);
        }
        for gutter in gutters.iter().flatten() {
            if !gutter
                .element
                .ancestors()
                .any(|up| blocks.contains_key(&up.id()))
            {
                left_out.insert(gutter.element.id());
            }
        }
        Self { blocks, left_out }
    }

    /// Whether a block is written in place of an element.
    pub(crate) fn writes(&self, element: NodeRef<'_, Node>) -> bool {
        self.blocks.contains_key(&element.id())
    }

    /// The code and the language of the block written in place of an element, taken.
    pub(crate) fn take(&mut self, element: NodeRef<'_, Node>) -> Option<(String, Option<String>)> {
        self.blocks.remove(&element.id())
    }

    /// Whether an element is left out beside a block.
    pub(crate) fn leaves_out(&self, element: NodeRef<'_, Node>) -> bool {
        self.left_out.contains(&element.id())
    }

    /// Whether an element is written as a block or left out beside one: what it holds is no list's
    /// items.
    pub(crate) fn holds(&self, element: NodeRef<'_, Node>) -> bool {
        self.writes(element) || self.leaves_out(element)
    }
}

struct Scanned<'a> {
    runs: Vec<Run<'a>>,
    areas: Vec<NodeRef<'a, Node>>,
    editors: Vec<(NodeRef<'a, Node>, String, String)>,
}

/// Numbered lines, textareas and editable code blocks, in page order.
fn scan<'a>(reading: &Reading<'a>) -> Scanned<'a> {
    let mut runs = Vec::new();
    let mut open: Vec<(Numbering, Run<'a>)> = Vec::new();
    let mut areas = Vec::new();
    let mut editors = Vec::new();
    let root = reading.html.tree.root();
    let mut left = vec![root];
    while let Some(at) = left.pop() {
        if at != root {
            let Some(element) = at.value().as_element() else {
                continue;
            };
            if !reading.shown(at) {
                continue;
            }
            if let Some((code, language)) = editor_code(reading, at) {
                editors.push((at, code, language));
                continue;
            }
            if html_tag(element) == "textarea" && holds_words(&written_text(at)) {
                areas.push(at);
            }
            if let Some(line) = element.attr("id").and_then(|id| LINE_ID.captures(id))
                && let Ok(number) = line[2].parse()
            {
                let by = Numbering::Id(line[1].to_ascii_lowercase());
                take(&mut open, &mut runs, by, at, number);
            }
            for attribute in NUMBER_ATTRIBUTES {
                if let Some(value) = element.attr(attribute)
                    && !value.is_empty()
                    && value.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(number) = value.parse()
                {
                    let by = Numbering::Attribute(attribute);
                    take(&mut open, &mut runs, by, at, number);
                }
            }
        }
        left.extend(
            at.children()
                .filter(|child| child.value().is_element())
                .rev(),
        );
    }
    runs.extend(
        open.into_iter()
            .map(|(_, run)| run)
            .filter(|run| run.len() >= LEAST_LINES),
    );
    Scanned {
        runs,
        areas,
        editors,
    }
}

/// Editable code can use one block per line instead of `pre` or `textarea`. A multiline
/// textbox that declares its code language gives each of those blocks a line ending.
fn editor_code(reading: &Reading<'_>, node: NodeRef<'_, Node>) -> Option<(String, String)> {
    let element = node.value().as_element()?;
    if reading.facts(node)?.state != State::Shown
        || !matches!(
            element.attr("contenteditable"),
            Some("true" | "plaintext-only" | "")
        )
        || element.attr("role") != Some("textbox")
        || element.attr("aria-multiline") != Some("true")
    {
        return None;
    }
    let language = language_name(element.attr("data-language")?)?;
    let mut lines = Vec::new();
    for child in node.children() {
        match child.value() {
            Node::Element(_) if !reading.shown(child) => {}
            Node::Element(_) if reading.facts(child).is_some_and(|facts| !facts.inline) => {
                lines.push(line_of(written_text(child)));
            }
            Node::Text(text) if !holds_words(&text.text) => {}
            Node::Comment(_) => {}
            _ => return None,
        }
    }
    let code = lines.join("\n");
    holds_words(&code).then_some((code, language))
}

/// A numbered element taken into the run open under its numbering.
fn take<'a>(
    open: &mut Vec<(Numbering, Run<'a>)>,
    runs: &mut Vec<Run<'a>>,
    by: Numbering,
    element: NodeRef<'a, Node>,
    number: u64,
) {
    let numbered = Numbered { element, number };
    match open.iter_mut().find(|(each, _)| *each == by) {
        Some((_, run))
            if run
                .last()
                .is_some_and(|last| last.number.checked_add(1) == Some(numbered.number)) =>
        {
            run.push(numbered);
        }
        Some((_, run)) => {
            let ended = std::mem::replace(run, vec![numbered]);
            if ended.len() >= LEAST_LINES {
                runs.push(ended);
            }
        }
        None => open.push((by, vec![numbered])),
    }
}

/// Whether a run is a gutter: every element's words its number, or none.
fn is_gutter(run: &[Numbered<'_>]) -> bool {
    run.iter().all(|line| {
        let words = written_text(line.element);
        let words = words.trim();
        words.is_empty() || words == line.number.to_string()
    })
}

/// The lowest element all of a run's elements lie in.
fn container_of<'a>(run: &[Numbered<'a>]) -> Option<NodeRef<'a, Node>> {
    // A run is in page order: what lies in the lowest element around its first and its last lies in
    // it, and so does all between them.
    let first = run.first()?.element;
    let last = run.last()?.element;
    let ups: Vec<_> = first.ancestors().map(|up| up.id()).collect();
    let lowest = last.ancestors().find(|up| ups.contains(&up.id()))?;
    let section = lowest
        .value()
        .as_element()
        .is_some_and(|element| matches!(html_tag(element), "tbody" | "thead" | "tfoot"));
    let table = lowest.parent().filter(|table| {
        table
            .value()
            .as_element()
            .is_some_and(|element| html_tag(element) == "table")
    });
    match table {
        Some(table) if section => Some(table),
        _ => Some(lowest),
    }
}

/// Whether `container` holds a run of lines, the gutters in it and nothing else but a few words.
fn is_only_code(container: NodeRef<'_, Node>, run: &[Numbered<'_>], gutters: &[Run<'_>]) -> bool {
    let known: usize = run
        .iter()
        .chain(gutters.iter().flatten())
        .filter(|line| {
            line.element == container || line.element.ancestors().any(|up| up == container)
        })
        .map(|line| characters(&written_text(line.element)))
        .sum();
    let spare = characters(&written_text(container)).saturating_sub(known);
    spare <= SPARE_CHARACTERS || spare as f64 <= known as f64 * SPARE_SHARE
}

/// How many characters a text holds, white space aside.
fn characters(text: &str) -> usize {
    text.chars().filter(|&c| !is_blank(c)).count()
}

/// A text with its white space left out.
fn squeezed(text: &str) -> String {
    text.chars().filter(|&c| !is_blank(c)).collect()
}

/// A line's words as a row of code.
fn line_of(mut text: String) -> String {
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    text
}

/// A textarea's words as code.
fn text_of(area: NodeRef<'_, Node>) -> String {
    let text = written_text(area);
    let start = LEADING_BLANK_LINES
        .find(&text)
        .map_or(0, |blank| blank.end());
    text[start..].trim_end().to_string()
}

/// The language the markup names for a viewer.
fn language_of_run(run: &[Numbered<'_>], container: NodeRef<'_, Node>) -> Option<String> {
    let own = |node: NodeRef<'_, Node>| node.value().as_element().and_then(language_of_element);
    run.first()
        .and_then(|first| own(first.element))
        .or_else(|| own(container))
        .or_else(|| {
            container.ancestors().find_map(|up| {
                up.value()
                    .as_element()
                    .and_then(|element| language_of_class(element.attr("class")))
            })
        })
}

/// The shown elements beside `container`, within `REPEAT_LEVELS` elements up (the body the
/// highest), that repeat its `code`, put in `found`.
fn repeats_beside(
    reading: &Reading<'_>,
    container: NodeRef<'_, Node>,
    code: &str,
    found: &mut IdSet,
) {
    let whole = squeezed(code);
    let lines = code.split('\n').count();
    let is_body = |node: NodeRef<'_, Node>| {
        node.value()
            .as_element()
            .is_some_and(|element| html_tag(element) == "body")
    };
    let mut path = container;
    for _ in 0..REPEAT_LEVELS {
        let Some(up) = path
            .parent()
            .filter(|up| up.value().is_element() && !is_body(path))
        else {
            break;
        };
        for sibling in up.children() {
            if sibling != path && sibling.value().is_element() {
                repeats_in(reading, sibling, &whole, lines, found);
            }
        }
        path = up;
    }
}

/// The elements under `top` (itself first) that repeat the code, `whole` with its white space left
/// out.
fn repeats_in(
    reading: &Reading<'_>,
    top: NodeRef<'_, Node>,
    whole: &str,
    lines: usize,
    found: &mut IdSet,
) {
    let mut left = vec![top];
    while let Some(at) = left.pop() {
        if !reading.shown(at) {
            continue;
        }
        let (words, numbers) = row_words_of(reading, at);
        let characters = words.chars().count();
        let rows = characters >= REPEAT_LEAST_CHARACTERS && whole.contains(words.as_str());
        if rows || (words.is_empty() && is_counting_up(&numbers, lines)) {
            found.insert(at.id());
        } else if characters <= REPEAT_SCAN_CHARACTERS {
            left.extend(at.children().filter(|child| child.value().is_element()));
        }
    }
}

/// An element's words, white space left out, with the numbers a drawn row has beside its code
/// apart, and those numbers.
fn row_words_of(reading: &Reading<'_>, element: NodeRef<'_, Node>) -> (String, Vec<u64>) {
    let mut words = String::new();
    let mut numbers = Vec::new();
    let mut left = vec![element];
    while let Some(at) = left.pop() {
        match at.value() {
            Node::Text(text) => words.extend(text.text.chars().filter(|&c| !is_blank(c))),
            Node::Element(_) if reading.shown(at) => match row_number(at) {
                Some(number) => numbers.push(number),
                None => left.extend(at.children().rev()),
            },
            _ => {}
        }
    }
    (words, numbers)
}

/// The number an element shows alone.
fn row_number(element: NodeRef<'_, Node>) -> Option<u64> {
    let own: String = element
        .children()
        .filter_map(|child| child.value().as_text().map(|text| &**text))
        .collect();
    let own = own.trim();
    let number = (!own.is_empty() && own.bytes().all(|b| b.is_ascii_digit()))
        .then(|| own.parse().ok())
        .flatten()?;
    element
        .children()
        .filter(|child| child.value().is_element())
        .all(|child| !holds_words(&written_text(child)))
        .then_some(number)
}

/// Whether numbers count up by one, `LEAST_LINES` of them at least and no more than the code has
/// lines.
fn is_counting_up(numbers: &[u64], lines: usize) -> bool {
    numbers.len() >= LEAST_LINES
        && numbers.len() <= lines
        && numbers
            .windows(2)
            .all(|pair| pair[0].checked_add(1) == Some(pair[1]))
}

#[cfg(test)]
#[path = "../../../tests/unit/clean/code/viewers.rs"]
mod tests;
