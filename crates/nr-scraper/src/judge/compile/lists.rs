//! The lists the judge's own reading of a reply takes from the seed (`lists.yaml`), each by its id
//! and compiled once.

use std::collections::HashMap;

use regex::Regex;

use crate::judge::inspect::select::ElementSelectors;
use crate::judge::page::LanguageNames;
use crate::judge::seed::List;

/// What the markup hides with the element itself (its content too).
pub(crate) const HIDING_MARKUP: &str = "hiding-markup";
/// Elements whose content no reader is shown as the page's (kept for later, menus).
const UNSHOWN_CONTENT: &str = "unshown-content";
/// An input or textarea so named (its name or id) is a captcha's: no field a visitor fills.
const CAPTCHA_FIELD_NAMES: &str = "captcha-field-names";
/// A textarea so named is a captcha's answer: no field a visitor fills.
const CAPTCHA_ANSWER_FIELD_NAMES: &str = "captcha-answer-field-names";
/// An element whose class or id says so holds an error (`error_headings`).
const ERROR_NAMES: &str = "error-names";
/// An `itemtype` that declares a product.
const PRODUCT_TYPES: &str = "product-types";
/// JSON-LD that declares a product.
const PRODUCT_JSON_LD: &str = "product-json-ld";
/// JSON-LD that declares a list of items.
const ITEM_LIST_JSON_LD: &str = "item-list-json-ld";
/// An element whose class says so is a widget that shows nothing of the page.
const UNSHOWN_WIDGETS: &str = "unshown-widgets";
/// A `data-size` that says a widget is invisible: no shown name is taken from it.
const INVISIBLE_WIDGET_SIZES: &str = "invisible-widget-sizes";
/// The attributes that carry a widget's key: their names are shown names of an element carrying
/// one.
const WIDGET_KEY_ATTRIBUTES: &str = "widget-key-attributes";
/// A word of a path (lower case, split at `/`, `.` and `_`) that names a check (`url:
/// check-address`).
const CHECK_PATH_WORDS: &str = "check-path-words";
/// A word of a path that names a check outright.
const CHECK_NAMED_OUTRIGHT: &str = "check-named-outright";

/// A response header only a proxy writes (its name, lower case).
const PROXY_ERROR_HEADERS: &str = "proxy-error-headers";

/// Elements drawn with no text, content though they hold none.
pub(crate) const DRAWN_CONTENT: &str = "drawn-content";
/// A loader by its markup: what the probe and the parsed document's `loaders()` take for one,
/// beside those named.
pub(crate) const DECLARED_LOADERS: &str = "declared-loaders";
/// The page's main content: what `main_shown_text` counts the text of.
const MAIN_CONTENT: &str = "main-content";
/// What frames the page's content: what `unframed_shown_text` leaves out.
const PAGE_FRAME: &str = "page-frame";

/// The languages by their names in their own languages.
const LANGUAGE_NAMES: &str = "language-names";

const NAME_LISTS: [&str; 1] = [LANGUAGE_NAMES];
/// Where a page keeps content for later: what `parked_text` counts the text of.
const PARKED_CONTENT: &str = "parked-content";
/// A list of ids in a page's JSON data (`data_lists_ids`).
const ID_LIST_JSON: &str = "id-list-json";

const SELECTOR_LISTS: [&str; 7] = [
    HIDING_MARKUP,
    UNSHOWN_CONTENT,
    DRAWN_CONTENT,
    DECLARED_LOADERS,
    MAIN_CONTENT,
    PAGE_FRAME,
    PARKED_CONTENT,
];
/// The selector lists the streaming pass reads: each a selector of an element by itself.
const STREAMED: [&str; 5] = [
    HIDING_MARKUP,
    UNSHOWN_CONTENT,
    MAIN_CONTENT,
    PAGE_FRAME,
    PARKED_CONTENT,
];
const TEXT_LISTS: [&str; 13] = [
    CAPTCHA_FIELD_NAMES,
    CAPTCHA_ANSWER_FIELD_NAMES,
    ERROR_NAMES,
    PRODUCT_TYPES,
    PRODUCT_JSON_LD,
    ITEM_LIST_JSON_LD,
    ID_LIST_JSON,
    UNSHOWN_WIDGETS,
    INVISIBLE_WIDGET_SIZES,
    WIDGET_KEY_ATTRIBUTES,
    CHECK_PATH_WORDS,
    CHECK_NAMED_OUTRIGHT,
    PROXY_ERROR_HEADERS,
];

#[derive(Debug)]
pub(crate) struct Lists {
    /// The lists the streaming pass reads, as written.
    pub hiding_markup_css: String,
    pub unshown_content_css: String,
    pub main_content_css: String,
    pub page_frame_css: String,
    pub parked_content_css: String,
    /// `drawn-content` and `declared-loaders` as written.
    pub drawn_content: String,
    pub declared_loaders: String,
    pub captcha_field_names: Regex,
    pub captcha_answer_field_names: Regex,
    pub error_names: Regex,
    pub product_types: Regex,
    pub product_json_ld: Regex,
    pub item_list_json_ld: Regex,
    pub id_list_json: Regex,
    pub unshown_widgets: Regex,
    pub invisible_widget_sizes: Regex,
    pub widget_key_attributes: Regex,
    pub check_path_words: Regex,
    pub check_named_outright: Regex,
    pub proxy_error_headers: Regex,
    pub language_names: LanguageNames,
    /// The selector lists only rules read (`seen` or `empty` of a list, `list(id)`), by id, as
    /// written: where a part of a page that a rule's sign and its decision both find is written
    /// once.
    pub rules_lists: Vec<(String, String)>,
}

impl Lists {
    /// The selectors of the selector list `id`, as written (joined by `, `).
    pub(crate) fn selectors(&self, id: &str) -> Option<&str> {
        Some(match id {
            HIDING_MARKUP => &self.hiding_markup_css,
            UNSHOWN_CONTENT => &self.unshown_content_css,
            DRAWN_CONTENT => &self.drawn_content,
            DECLARED_LOADERS => &self.declared_loaders,
            MAIN_CONTENT => &self.main_content_css,
            PAGE_FRAME => &self.page_frame_css,
            PARKED_CONTENT => &self.parked_content_css,
            _ => return None,
        })
    }

    /// The selector lists, the judge's own and the rules', by their ids.
    pub(crate) fn selector_lists(&self) -> impl Iterator<Item = (&str, &str)> {
        SELECTOR_LISTS
            .into_iter()
            .filter_map(|id| self.selectors(id).map(|css| (id, css)))
            .chain(
                self.rules_lists
                    .iter()
                    .map(|(id, css)| (id.as_str(), css.as_str())),
            )
    }

    pub(crate) fn compile(lists: &[List]) -> Result<Self, String> {
        let mut written = HashMap::new();
        let mut texts = HashMap::new();
        let mut language_names = None;
        let mut rules_lists = Vec::new();
        for list in lists {
            let id = list.id.as_str();
            let problem = |p: String| format!("list `{id}`: {p}");
            let given = [
                list.words.as_ref().map(Vec::len),
                list.patterns.as_ref().map(Vec::len),
                list.selectors.as_ref().map(Vec::len),
                list.names.as_ref().map(std::collections::BTreeMap::len),
            ];
            if given.iter().flatten().count() != 1 || given.contains(&Some(0)) {
                return Err(problem(
                    "lists one of words, patterns, selectors or names, at least one".into(),
                ));
            }
            if let Some(names) = &list.names {
                if !NAME_LISTS.contains(&id) {
                    return Err(problem(read_as(id)));
                }
                language_names = Some(LanguageNames::compile(names).map_err(problem)?);
            } else if let Some(items) = &list.selectors {
                let joined = items.join(", ");
                if !SELECTOR_LISTS.contains(&id) {
                    if TEXT_LISTS.contains(&id) || NAME_LISTS.contains(&id) {
                        return Err(problem(read_as(id)));
                    }
                    // A list of the rules' own, which they read by its id (`seen` or `empty` of
                    // a list, `list(id)`).
                    rules_lists.push((id.to_string(), joined));
                    continue;
                }
                if STREAMED.contains(&id)
                    && !matches!(ElementSelectors::default().add(&joined), Ok(Some(_)))
                {
                    return Err(problem(format!(
                        "selectors {joined:?}: the pass reads selectors of an element by itself \
                         (a tag, attribute tests, `:not()` of one)"
                    )));
                }
                written.insert(id, joined);
            } else {
                if !TEXT_LISTS.contains(&id) {
                    return Err(problem(read_as(id)));
                }
                texts.insert(id, text_pattern(list).map_err(problem)?);
            }
        }
        let mut written = |id: &str| {
            written
                .remove(id)
                .ok_or_else(|| format!("list `{id}` is in no lists.yaml"))
        };
        let (hiding_markup_css, unshown_content_css) =
            (written(HIDING_MARKUP)?, written(UNSHOWN_CONTENT)?);
        let (main_content_css, page_frame_css) = (written(MAIN_CONTENT)?, written(PAGE_FRAME)?);
        let (drawn_content, declared_loaders) =
            (written(DRAWN_CONTENT)?, written(DECLARED_LOADERS)?);
        let parked_content_css = written(PARKED_CONTENT)?;
        let mut text = |id: &str| {
            texts
                .remove(id)
                .ok_or_else(|| format!("list `{id}` is in no lists.yaml"))
        };
        Ok(Self {
            hiding_markup_css,
            unshown_content_css,
            main_content_css,
            page_frame_css,
            parked_content_css,
            drawn_content,
            declared_loaders,
            captcha_field_names: text(CAPTCHA_FIELD_NAMES)?,
            captcha_answer_field_names: text(CAPTCHA_ANSWER_FIELD_NAMES)?,
            error_names: text(ERROR_NAMES)?,
            product_types: text(PRODUCT_TYPES)?,
            product_json_ld: text(PRODUCT_JSON_LD)?,
            item_list_json_ld: text(ITEM_LIST_JSON_LD)?,
            id_list_json: text(ID_LIST_JSON)?,
            unshown_widgets: text(UNSHOWN_WIDGETS)?,
            invisible_widget_sizes: text(INVISIBLE_WIDGET_SIZES)?,
            widget_key_attributes: text(WIDGET_KEY_ATTRIBUTES)?,
            check_path_words: text(CHECK_PATH_WORDS)?,
            check_named_outright: text(CHECK_NAMED_OUTRIGHT)?,
            proxy_error_headers: text(PROXY_ERROR_HEADERS)?,
            language_names: language_names
                .ok_or_else(|| format!("list `{LANGUAGE_NAMES}` is in no lists.yaml"))?,
            rules_lists,
        })
    }
}

/// What is wrong with a list no part of the judge reads as it is written (a list of selectors the
/// judge does not read itself is the rules').
fn read_as(id: &str) -> String {
    if SELECTOR_LISTS.contains(&id) {
        "is read as selectors".into()
    } else if TEXT_LISTS.contains(&id) {
        "is read as words or patterns".into()
    } else if NAME_LISTS.contains(&id) {
        "is read as names".into()
    } else {
        "no part of the judge reads it".into()
    }
}

/// One pattern for a text list: its words found anywhere in any ASCII case, or any of its patterns.
fn text_pattern(list: &List) -> Result<Regex, String> {
    let pattern = match (&list.words, &list.patterns) {
        (Some(words), _) => {
            let words: Vec<String> = words.iter().map(|w| regex::escape(w)).collect();
            format!("(?i-u:{})", words.join("|"))
        }
        (None, Some(patterns)) => {
            for p in patterns {
                Regex::new(p).map_err(|e| format!("pattern {p:?}: {e}"))?;
            }
            let patterns: Vec<String> = patterns.iter().map(|p| format!("(?:{p})")).collect();
            patterns.join("|")
        }
        (None, None) => unreachable!("a selector list"),
    };
    Regex::new(&pattern).map_err(|e| format!("pattern {pattern:?}: {e}"))
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/compile/lists.rs"]
mod tests;
