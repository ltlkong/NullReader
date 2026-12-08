//! A parsed page as the rules' tree conditions read it.

mod drawing;
mod items;
mod languages;
pub(crate) mod listed;
mod texts;
mod written;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Arc, Mutex, MutexGuard};

use nr_shared::site::{UrlCleaner, same_site};
use regex::Regex;
use url::Url;

pub use self::drawing::Drawing;
pub(crate) use self::languages::LanguageNames;
pub(crate) use self::written::Conditions;
use crate::judge::compile::{
    DECLARED_LOADERS, DRAWN_CONTENT, HIDING_MARKUP, Lists, PATTERN_SIZE_LIMIT,
};
use crate::judge::judging::Replied;
use crate::judge::judging::{check_address, sent_home};
use crate::judge::seed::ProbeParams;
use crate::judge::tree::{
    Args, Css, Functions, Item, NodeId, NodeKind, Packages, Scalar, Tree, Value, XPath, XPathReader,
};

/// A function a rule's expression may call, with the fewest and the most arguments it takes.
const FUNCTIONS: [(&str, usize, usize); 27] = [
    ("css", 1, 1),
    ("list", 1, 1),
    ("matches", 2, 3),
    ("squeeze", 1, 1),
    ("shown-texts", 1, 2),
    ("shown-length", 1, 2),
    ("shown-text", 1, 2),
    ("joined-text", 1, 2),
    ("word-count", 1, 1),
    ("distinct-word-count", 1, 1),
    ("words-not-in", 2, 2),
    ("json-prose", 1, 1),
    ("script-prose", 1, 1),
    ("most-script-prose-words", 1, 1),
    ("loaders", 0, 0),
    ("drawn", 1, 1),
    ("unfilled-text", 2, 2),
    ("loading-items", 3, 3),
    ("partly-loading-items", 3, 3),
    ("placeholder-rows", 2, 2),
    ("copied-items", 2, 2),
    ("unshown-listed", 3, 3),
    ("undrawn-listed-ids", 2, 2),
    ("check-address", 2, 2),
    ("sent-home", 2, 2),
    ("same-site", 2, 2),
    ("offered-languages", 2, 2),
];

/// XPath 1.0's own functions.
const CORE: [&str; 27] = [
    "last",
    "position",
    "count",
    "id",
    "local-name",
    "namespace-uri",
    "name",
    "string",
    "concat",
    "starts-with",
    "contains",
    "substring-before",
    "substring-after",
    "substring",
    "string-length",
    "normalize-space",
    "translate",
    "boolean",
    "not",
    "true",
    "false",
    "lang",
    "number",
    "sum",
    "floor",
    "ceiling",
    "round",
];

/// The variables an expression may read.
const VARIABLES: [&str; 5] = ["status", "asked-url", "final-url", "live", "at-rest"];

/// An expression ready to evaluate.
pub(crate) struct Expression {
    compiled: Box<dyn XPath>,
    variables: Vec<String>,
}

impl std::fmt::Debug for Expression {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Expression")
            .field("variables", &self.variables)
            .finish_non_exhaustive()
    }
}

/// What reading parsed pages takes of a seed set, compiled once.
pub(crate) struct PageSet {
    packages: Packages,
    selectors: HashMap<String, Box<dyn Css>>,
    /// The selector lists of `lists.yaml`, by id, as written: what `list(id)` finds.
    lists: HashMap<String, String>,
    patterns: HashMap<(String, String), Regex>,
    hidden: Box<dyn Css>,
    drawn: Box<dyn Css>,
    loaders_declared: Box<dyn Css>,
    loader_controls: Box<dyn Css>,
    loader_named: Regex,
    loader_text_max: usize,
}

impl std::fmt::Debug for PageSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageSet")
            .field("selectors", &self.selectors.len())
            .field("patterns", &self.patterns.len())
            .finish_non_exhaustive()
    }
}

/// The pattern the named condition `source` writes as one string, as written; none when `source`
/// is not one string.
pub(crate) fn condition_text(source: &str) -> Result<Option<String>, String> {
    written::literal(source)
}

/// `pattern` with `flags` as the `regex` crate compiles it: `\b` is an ASCII word boundary.
fn pattern(pattern: &str, flags: &str) -> Result<Regex, String> {
    if let Some(bad) = flags.chars().find(|c| !"ims".contains(*c)) {
        return Err(format!("pattern flag `{bad}` is none of i, m, s"));
    }
    let mut source = String::with_capacity(pattern.len() + 8);
    if !flags.is_empty() {
        source.push_str(&format!("(?{flags})"));
    }
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            source.push(c);
            continue;
        }
        match chars.next() {
            Some('b') => source.push_str(r"(?-u:\b)"),
            Some('B') => source.push_str(r"(?-u:\B)"),
            Some(other) => {
                source.push('\\');
                source.push(other);
            }
            None => source.push('\\'),
        }
    }
    regex::RegexBuilder::new(&source)
        .size_limit(PATTERN_SIZE_LIMIT)
        .build()
        .map_err(|e| format!("pattern {pattern:?}: {e}"))
}

impl PageSet {
    /// `lists`: every selector list of the seed by its id, what `list(id)` reads.
    pub(crate) fn new(
        packages: Packages,
        lists: HashMap<String, String>,
        probe: &ProbeParams,
    ) -> Result<Self, String> {
        let css = |id: &str| match lists.get(id) {
            Some(selector) => packages.css.compile(selector),
            None => Err(format!("no selector list `{id}`")),
        };
        Ok(Self {
            hidden: css(HIDING_MARKUP)?,
            drawn: css(DRAWN_CONTENT)?,
            loaders_declared: css(DECLARED_LOADERS)?,
            loader_controls: packages.css.compile(&probe.loaders.controls)?,
            loader_named: pattern(&probe.loaders.named, "i")?,
            loader_text_max: probe.loader_text_max as usize,
            selectors: HashMap::new(),
            patterns: HashMap::new(),
            lists,
            packages,
        })
    }

    /// The selectors of the selector list `id` of `lists.yaml`, as written.
    pub(crate) fn list(&self, id: &str) -> Option<&str> {
        self.lists.get(id).map(String::as_str)
    }

    /// A selector a rule writes, compiled once however often it is written.
    pub(crate) fn selector(&mut self, selector: &str) -> Result<(), String> {
        if !self.selectors.contains_key(selector) {
            let compiled = self.packages.css.compile(selector)?;
            self.selectors.insert(selector.to_string(), compiled);
        }
        Ok(())
    }

    /// An expression a rule writes, checked and compiled.
    pub(crate) fn expression(
        &mut self,
        source: &str,
        conditions: &Conditions,
    ) -> Result<Expression, String> {
        let problem = |p: String| format!("xpath {source:?}: {p}");
        let expanded = written::expand(source, conditions).map_err(problem)?;
        let named = written::named(&expanded).map_err(problem)?;
        for variable in &named.variables {
            if !VARIABLES.contains(&variable.as_str()) {
                return Err(problem(format!(
                    "`${variable}` is no condition (conditions.yaml) and none of the variables: {}",
                    VARIABLES.join(", ")
                )));
            }
        }
        for call in &named.calls {
            let name = call.name.as_str();
            let Some((_, least, most)) = FUNCTIONS.iter().find(|(f, ..)| *f == name) else {
                if CORE.contains(&name) {
                    continue;
                }
                return Err(problem(format!("no function `{name}()`")));
            };
            if !(*least..=*most).contains(&call.arguments.len()) {
                return Err(problem(format!(
                    "`{name}()` takes {least} to {most} arguments, not {}",
                    call.arguments.len()
                )));
            }
            match (name, call.arguments.as_slice()) {
                ("css", [Some(selector)]) => self.selector(selector).map_err(problem)?,
                ("css", _) => {
                    return Err(problem(
                        "css() takes its selector written as a string".into(),
                    ));
                }
                ("list", [Some(id)]) => {
                    let selector = self.lists.get(id.as_str()).cloned().ok_or_else(|| {
                        problem(format!("list({id:?}) is no selector list of lists.yaml"))
                    })?;
                    self.selector(&selector).map_err(problem)?;
                }
                ("list", _) => {
                    return Err(problem("list() takes its id written as a string".into()));
                }
                ("matches", [_, Some(p), rest @ ..]) => {
                    let flags = match rest {
                        [] => "",
                        [Some(flags)] => flags.as_str(),
                        _ => {
                            return Err(problem(
                                "matches() takes its flags written as a string".into(),
                            ));
                        }
                    };
                    if let Entry::Vacant(new) = self.patterns.entry((p.clone(), flags.to_string()))
                    {
                        new.insert(pattern(p, flags).map_err(problem)?);
                    }
                }
                ("matches", _) => {
                    return Err(problem(
                        "matches() takes its pattern written as a string".into(),
                    ));
                }
                _ => {}
            }
        }
        let compiled = self.packages.xpath.compile(&expanded).map_err(problem)?;
        Ok(Expression {
            compiled,
            variables: named.variables,
        })
    }

    /// The pattern the named condition `source` writes as one string, compiled as `matches()`
    /// compiles it with no flags: the one compiled pattern a rule's xpath reads by its name and its
    /// fact names (`$<id>`); none when `source` is not one string.
    pub(crate) fn condition_pattern(&mut self, source: &str) -> Result<Option<Regex>, String> {
        let Some(text) = condition_text(source)? else {
            return Ok(None);
        };
        let compiled = match self.patterns.entry((text, String::new())) {
            Entry::Occupied(known) => known.get().clone(),
            Entry::Vacant(new) => {
                let compiled = pattern(&new.key().0, "")?;
                new.insert(compiled).clone()
            }
        };
        Ok(Some(compiled))
    }

    /// `html` parsed.
    pub(crate) fn parse(&self, html: &str) -> Box<dyn Tree> {
        self.packages.tree.parse(html)
    }
}

/// What is kept of one page once read of it, each read once however many rules ask.
#[derive(Default)]
struct Kept {
    selected: HashMap<String, Arc<Vec<NodeId>>>,
    /// By node: an element whose own text is not shown.
    unshown: Option<Result<Arc<Vec<bool>>, String>>,
    hidden: Option<Arc<Vec<NodeId>>>,
    drawn: Option<Arc<Vec<NodeId>>>,
    loaders: Option<Arc<Vec<NodeId>>>,
    shown: HashMap<Asked, Arc<Vec<NodeId>>>,
}

/// The roots and the excluded elements the shown texts were asked of.
type Asked = (Vec<NodeId>, Vec<NodeId>);

/// The judge's measures of one parsed page: the functions its expressions call.
struct Measures<'a> {
    set: &'a PageSet,
    tree: &'a dyn Tree,
    lists: &'a Lists,
    cleaner: &'a dyn UrlCleaner,
    /// What the page's browser drew of it, when it said.
    drawing: Option<&'a Drawing>,
    /// The tree is the parse of all of the page, not of its first part alone.
    whole: bool,
    kept: Mutex<Kept>,
}

/// Why a parsed page could not be read for an expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unread {
    /// The expression could not be evaluated: the problem.
    Expression(String),
    /// What its browser drew cannot be lined up with it: why.
    Drawing(String),
}

/// One parsed page being read by a rule set's tree conditions.
pub(crate) struct Reading<'a> {
    measures: Measures<'a>,
    reader: Box<dyn XPathReader + 'a>,
}

impl<'a> Reading<'a> {
    pub(super) fn new(
        set: &'a PageSet,
        tree: &'a dyn Tree,
        lists: &'a Lists,
        cleaner: &'a dyn UrlCleaner,
    ) -> Self {
        Self {
            measures: Measures {
                set,
                tree,
                lists,
                cleaner,
                drawing: None,
                whole: true,
                kept: Mutex::default(),
            },
            reader: set.packages.xpath.reader(tree),
        }
    }

    /// The page read as its browser drew it (`drawing`), where it said; `whole`.
    pub(super) fn drawn(mut self, drawing: Option<&'a Drawing>, whole: bool) -> Self {
        self.measures.drawing = drawing;
        self.measures.whole = whole;
        self
    }

    /// How many elements `selector` (one the set compiled) finds.
    pub(super) fn count(&self, selector: &str) -> u64 {
        self.measures
            .selected(selector)
            .map_or(0, |s| s.len() as u64)
    }

    /// Whether `expression` holds of the page, in reply `reply`.
    pub(super) fn holds(&self, expression: &Expression, reply: &Replied) -> Result<bool, Unread> {
        let variables: Vec<(String, Scalar)> = expression
            .variables
            .iter()
            .map(|name| (name.clone(), variable(name, reply)))
            .collect();
        match self
            .reader
            .evaluate(expression.compiled.as_ref(), &variables, &self.measures)
        {
            Ok(value) => Ok(value.truth()),
            Err(problem) => Err(match self.measures.unlined() {
                Some(why) => Unread::Drawing(why),
                None => Unread::Expression(problem),
            }),
        }
    }
}

/// The value of a variable an expression reads ([`VARIABLES`]).
fn variable(name: &str, reply: &Replied) -> Scalar {
    let live = reply.measurements.is_some();
    match name {
        "status" => Scalar::Number(f64::from(reply.status)),
        "asked-url" => Scalar::Text(reply.asked_url.clone()),
        "final-url" => Scalar::Text(reply.final_url.clone()),
        "live" => Scalar::Flag(live),
        "at-rest" => Scalar::Flag(crate::judge::ready::at_rest(
            reply.measurements.as_ref(),
            reply.loading,
        )),
        _ => Scalar::Flag(false),
    }
}

fn nodes(elements: &[NodeId]) -> Value {
    Value::Nodes(elements.iter().map(|n| Item::Node(*n)).collect())
}

impl Measures<'_> {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().expect("kept lock")
    }

    fn selected(&self, selector: &str) -> Option<Arc<Vec<NodeId>>> {
        if let Some(known) = self.kept().selected.get(selector) {
            return Some(known.clone());
        }
        let found = Arc::new(self.set.selectors.get(selector)?.select(self.tree));
        self.kept()
            .selected
            .insert(selector.to_string(), found.clone());
        Some(found)
    }

    /// The elements the markup hides, themselves.
    fn hidden(&self) -> Arc<Vec<NodeId>> {
        if let Some(known) = &self.kept().hidden {
            return known.clone();
        }
        let found = Arc::new(self.set.hidden.select(self.tree));
        self.kept().hidden = Some(found.clone());
        found
    }

    /// By node, whether an element's own text is not shown.
    fn unshown(&self) -> Result<Arc<Vec<bool>>, String> {
        if let Some(known) = &self.kept().unshown {
            return known.clone();
        }
        let unshown = if let Some(drawing) = self.drawing {
            drawing::undrawn(self.tree, drawing, self.whole).map(Arc::new)
        } else {
            let mut unshown = vec![false; self.tree.len()];
            for hidden in self.hidden().iter() {
                let end = self.tree.end(*hidden) as usize;
                unshown[*hidden as usize..end].fill(true);
            }
            Ok(Arc::new(unshown))
        };
        self.kept().unshown = Some(unshown.clone());
        unshown
    }

    /// Why the page's drawing cannot be lined up with it, once that was found.
    fn unlined(&self) -> Option<String> {
        match &self.kept().unshown {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        }
    }

    /// The elements drawn with no text, anywhere in the page.
    fn drawn_content(&self) -> Arc<Vec<NodeId>> {
        if let Some(known) = &self.kept().drawn {
            return known.clone();
        }
        let found = Arc::new(self.set.drawn.select(self.tree));
        self.kept().drawn = Some(found.clone());
        found
    }

    fn shown(&self, roots: Vec<NodeId>, excluded: Vec<NodeId>) -> Result<Arc<Vec<NodeId>>, String> {
        let key = (roots, excluded);
        if let Some(known) = self.kept().shown.get(&key) {
            return Ok(known.clone());
        }
        let texts = Arc::new(texts::shown_texts(
            self.tree,
            &key.0,
            &key.1,
            &self.unshown()?,
        ));
        self.kept().shown.insert(key, texts.clone());
        Ok(texts)
    }

    /// Whether an element lies, below `root`, in a `noscript` or a kept template.
    fn kept_away_below(&self, element: NodeId, root: NodeId) -> bool {
        let mut up = self.tree.parent(element);
        while let Some(n) = up.filter(|n| *n != root) {
            if self.tree.name(n) == "noscript" || texts::is_kept_template(self.tree, n) {
                return true;
            }
            up = self.tree.parent(n);
        }
        false
    }

    /// The elements under `roots` drawn with no text.
    fn drawn(&self, roots: &[NodeId]) -> Result<Vec<NodeId>, String> {
        let content = self.drawn_content();
        let unshown = self.unshown()?;
        let mut found = Vec::new();
        for &root in roots {
            let from = content.partition_point(|n| *n <= root);
            for &n in &content[from..] {
                if n >= self.tree.end(root) {
                    break;
                }
                if !unshown[n as usize] && !self.kept_away_below(n, root) {
                    found.push(n);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// Whether an element is named for loading.
    fn named_loader(&self, n: NodeId) -> bool {
        let tree = self.tree;
        let name = tree.name(n);
        let named = &self.set.loader_named;
        if name.contains('-') && named.is_match(name) {
            return true;
        }
        if name == "img" {
            return false;
        }
        let class_and_id = format!(
            "{} {}",
            tree.attr(n, "class").unwrap_or(""),
            tree.attr(n, "id").unwrap_or("")
        );
        if named.is_match(&class_and_id) {
            return true;
        }
        name == "svg"
            && (n + 1..tree.end(n)).any(|u| {
                tree.name(u) == "use"
                    && tree
                        .attr(u, "href")
                        .or_else(|| tree.attr(u, "xlink:href"))
                        .and_then(|address| address.split_once('#'))
                        .is_some_and(|(_, icon)| named.is_match(icon))
            })
    }

    /// The page's loaders: those its markup declares, and those named for loading that stand for
    /// content.
    fn loaders(&self) -> Result<Arc<Vec<NodeId>>, String> {
        if let Some(known) = &self.kept().loaders {
            return Ok(known.clone());
        }
        let tree = self.tree;
        let declared = self.set.loaders_declared.select(tree);
        let controls = self.set.loader_controls.select(tree);
        let unshown = self.unshown()?;
        let stands_for_content = |n: NodeId| {
            let from = controls.partition_point(|c| *c < n);
            if controls.get(from).is_some_and(|c| *c < tree.end(n)) {
                return false;
            }
            let mut up = tree.parent(n);
            while let Some(a) = up {
                if texts::holds(&controls, a) {
                    return false;
                }
                up = tree.parent(a);
            }
            let shown = texts::shown_texts(tree, &[n], &[], &unshown);
            texts::count_characters(tree, &shown) <= self.set.loader_text_max
        };
        let found: Vec<NodeId> = (0..tree.len() as NodeId)
            .filter(|n| tree.is_element(*n))
            .filter(|n| {
                texts::holds(&declared, *n) || self.named_loader(*n) && stands_for_content(*n)
            })
            .filter(|n| !unshown[*n as usize] && !self.kept_away_below(*n, 0))
            .collect();
        let found = Arc::new(found);
        self.kept().loaders = Some(found.clone());
        Ok(found)
    }

    fn items(&self) -> (Arc<Vec<NodeId>>, Arc<Vec<NodeId>>) {
        (self.drawn_content(), self.hidden())
    }

    fn same_site(address: &str, page: &str) -> bool {
        let Ok(page) = Url::parse(page) else {
            return false;
        };
        page.join(address)
            .is_ok_and(|address| same_site(&address, &page))
    }
}

impl Functions for Measures<'_> {
    fn call(&self, name: &str, args: &dyn Args) -> Option<Result<Value, String>> {
        if !FUNCTIONS.iter().any(|(f, ..)| *f == name) {
            return None;
        }
        Some(self.give(name, args))
    }
}

impl Measures<'_> {
    fn give(&self, name: &str, args: &dyn Args) -> Result<Value, String> {
        let tree = self.tree;
        let nodes_of = |index: usize| -> Result<Vec<NodeId>, String> {
            if index >= args.len() {
                return Ok(Vec::new());
            }
            match args.value(index)? {
                value @ Value::Nodes(_) => Ok(value.nodes()),
                _ => Err(format!("{name}() takes nodes")),
            }
        };
        let contents = |index: usize| -> Result<Vec<String>, String> {
            Ok(nodes_of(index)?
                .into_iter()
                .map(|n| texts::content(tree, n))
                .collect())
        };
        let count = |n: usize| Value::Number(n as f64);
        Ok(match name {
            "css" => {
                let selector = args.text(0)?;
                let found = self
                    .selected(&selector)
                    .ok_or_else(|| format!("css({selector:?}) was not written as a string"))?;
                nodes(&found)
            }
            "list" => {
                let id = args.text(0)?;
                let found = self
                    .set
                    .lists
                    .get(id.as_str())
                    .and_then(|selector| self.selected(selector))
                    .ok_or_else(|| format!("list({id:?}) was not written as a string"))?;
                nodes(&found)
            }
            "matches" => {
                let flags = if args.len() > 2 {
                    args.text(2)?
                } else {
                    String::new()
                };
                let key = (args.text(1)?, flags);
                let pattern = self.set.patterns.get(&key).ok_or_else(|| {
                    format!("matches(_, {:?}) was not written as a string", key.0)
                })?;
                Value::Flag(pattern.is_match(&args.text(0)?))
            }
            "squeeze" => Value::Text(texts::squeeze(&args.text(0)?)),
            "shown-texts" => nodes(&self.shown(nodes_of(0)?, nodes_of(1)?)?),
            "shown-length" => count(texts::count_characters(
                tree,
                &self.shown(nodes_of(0)?, nodes_of(1)?)?,
            )),
            "shown-text" => {
                Value::Text(texts::join(tree, &self.shown(nodes_of(0)?, nodes_of(1)?)?))
            }
            "joined-text" => Value::Text(texts::join(
                tree,
                &texts::all_texts(tree, &nodes_of(0)?, &nodes_of(1)?),
            )),
            "word-count" => count(texts::words(&args.text(0)?).len()),
            "distinct-word-count" => count(texts::distinct_words(&args.text(0)?)),
            "words-not-in" => Value::Text(texts::words_not_in(&args.text(0)?, &args.text(1)?)),
            "json-prose" => Value::Text(
                contents(0)?
                    .iter()
                    .flat_map(|t| texts::json_prose(t))
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            "script-prose" => Value::Text(
                contents(0)?
                    .iter()
                    .flat_map(|t| texts::script_prose(t))
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            "most-script-prose-words" => count(
                contents(0)?
                    .iter()
                    .map(|t| texts::most_prose_words(t))
                    .sum(),
            ),
            "loaders" => nodes(&self.loaders()?),
            "drawn" => nodes(&self.drawn(&nodes_of(0)?)?),
            "unfilled-text" | "loading-items" | "partly-loading-items" | "placeholder-rows"
            | "copied-items" => {
                let (drawn, hidden) = self.items();
                let hidden_itself = |n: NodeId| texts::holds(&hidden, n);
                let items = items::ItemsOf {
                    tree,
                    drawn: &drawn,
                    hidden_itself: &hidden_itself,
                };
                let roots = nodes_of(0)?;
                Value::Number(match name {
                    "unfilled-text" => items.unfilled_text(&roots, args.number(1)?),
                    "loading-items" => items.loading_items(&roots, &nodes_of(1)?, args.number(2)?),
                    "partly-loading-items" => {
                        items.partly_loading_items(&roots, &nodes_of(1)?, &nodes_of(2)?)
                    }
                    "placeholder-rows" => items.placeholder_rows(&roots, &nodes_of(1)?),
                    _ => items.copied_items(&roots, &nodes_of(1)?),
                })
            }
            "unshown-listed" => Value::Number(listed::unshown_listed(
                &contents(0)?,
                &args.text(1)?,
                args.number(2)?,
            )),
            "undrawn-listed-ids" => Value::Number(listed::undrawn_listed_ids(
                &contents(0)?,
                || {
                    let body = (0..tree.len() as NodeId).find(|n| tree.name(*n) == "body");
                    body.map(|b| b + 1..tree.end(b))
                        .into_iter()
                        .flatten()
                        .filter(|n| tree.kind(*n) == NodeKind::Element)
                        .flat_map(|n| {
                            (0..tree.attribute_count(n)).filter_map(move |i| tree.attribute(n, i))
                        })
                        .map(|(_, value)| value.to_string())
                        .collect()
                },
                args.number(1)?,
            )),
            "check-address" => {
                Value::Flag(check_address(&args.text(0)?, &args.text(1)?, self.lists))
            }
            "sent-home" => Value::Flag(sent_home(&args.text(0)?, &args.text(1)?, self.cleaner)?),
            "same-site" => Value::Flag(Self::same_site(&args.text(0)?, &args.text(1)?)),
            "offered-languages" => Value::Text(languages::offered_languages(
                tree,
                &nodes_of(0)?,
                &args.text(1)?,
                &self.lists.language_names,
            )),
            other => return Err(format!("no function {other}()")),
        })
    }
}
