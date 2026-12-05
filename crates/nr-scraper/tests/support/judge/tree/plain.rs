//! Stand-ins for the tree layer's three packages, written here with no package at all.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nr_scraper::judge::tree::{
    Args, Css, CssEngine, Functions, Item, NodeId, NodeKind, Packages, Scalar, Tree, TreeBuilder,
    Value, XPath, XPathEngine, XPathReader,
};

/// The stand-in packages, and how many documents they have parsed.
pub(crate) fn packages() -> (Packages, Arc<AtomicUsize>) {
    let parsed = Arc::new(AtomicUsize::new(0));
    let packages = Packages {
        tree: Arc::new(Builder(parsed.clone())),
        css: Arc::new(Selectors),
        xpath: Arc::new(Calls),
    };
    (packages, parsed)
}

/// The real packages, with a count of the documents parsed.
pub(crate) fn counted() -> (Packages, Arc<AtomicUsize>) {
    struct Counting(Arc<dyn TreeBuilder>, Arc<AtomicUsize>);
    impl TreeBuilder for Counting {
        fn parse(&self, html: &str) -> Box<dyn Tree> {
            self.1.fetch_add(1, Ordering::SeqCst);
            self.0.parse(html)
        }
    }
    let parsed = Arc::new(AtomicUsize::new(0));
    let mut packages = nr_scraper::judge::tree::packages();
    packages.tree = Arc::new(Counting(packages.tree, parsed.clone()));
    (packages, parsed)
}

// ---- the tree ---------------------------------------------------------------

struct Node {
    kind: NodeKind,
    parent: Option<NodeId>,
    prev: Option<NodeId>,
    next: Option<NodeId>,
    end: NodeId,
    name: String,
    attributes: Vec<(String, String)>,
    text: String,
}

struct Plain(Vec<Node>);

struct Builder(Arc<AtomicUsize>);

const VOID: [&str; 6] = ["meta", "br", "img", "input", "link", "hr"];

impl Plain {
    fn push(&mut self, kind: NodeKind, parent: Option<NodeId>, name: &str, text: &str) -> NodeId {
        let id = self.0.len() as NodeId;
        let prev = parent.and_then(|p| {
            let mut last = None;
            let mut child = (self.0[p as usize].end > p + 1).then_some(p + 1);
            while let Some(c) = child {
                last = Some(c);
                child = self.0[c as usize].next;
            }
            last
        });
        if let Some(prev) = prev {
            self.0[prev as usize].next = Some(id);
        }
        self.0.push(Node {
            kind,
            parent,
            prev,
            next: None,
            end: id + 1,
            name: name.to_string(),
            attributes: Vec::new(),
            text: text.to_string(),
        });
        let mut up = parent;
        while let Some(p) = up {
            self.0[p as usize].end = id + 1;
            up = self.0[p as usize].parent;
        }
        id
    }
}

impl TreeBuilder for Builder {
    /// Plain markup: tags with quoted attributes, text, comments; nothing is repaired.
    fn parse(&self, html: &str) -> Box<dyn Tree> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let mut tree = Plain(Vec::new());
        let root = tree.push(NodeKind::Document, None, "", "");
        let mut open = vec![root];
        let mut rest = html;
        while !rest.is_empty() {
            let parent = *open.last().unwrap_or(&root);
            if let Some(after) = rest.strip_prefix("<!--") {
                rest = after.split_once("-->").map_or("", |(_, r)| r);
            } else if let Some(after) = rest.strip_prefix("</") {
                let (_, r) = after.split_once('>').unwrap_or((after, ""));
                if open.len() > 1 {
                    open.pop();
                }
                rest = r;
            } else if rest.starts_with("<!") {
                rest = rest.split_once('>').map_or("", |(_, r)| r);
            } else if let Some(after) = rest.strip_prefix('<') {
                let (tag, r) = after.split_once('>').unwrap_or((after, ""));
                let tag = tag.trim_end_matches('/');
                let (name, attributes) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
                let name = name.to_ascii_lowercase();
                let id = tree.push(NodeKind::Element, Some(parent), &name, "");
                let mut attributes = attributes.trim();
                while !attributes.is_empty() {
                    let end = attributes
                        .find(|c: char| c == '=' || c.is_whitespace())
                        .unwrap_or(attributes.len());
                    let key = attributes[..end].to_ascii_lowercase();
                    attributes = attributes[end..].trim_start();
                    let mut value = "";
                    if let Some(after) = attributes.strip_prefix('=') {
                        let after = after.trim_start();
                        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
                        if let Some(q) = quote {
                            let (v, r) = after[1..].split_once(q).unwrap_or((&after[1..], ""));
                            value = v;
                            attributes = r.trim_start();
                        } else {
                            let end = after.find(char::is_whitespace).unwrap_or(after.len());
                            value = &after[..end];
                            attributes = after[end..].trim_start();
                        }
                    }
                    tree.0[id as usize]
                        .attributes
                        .push((key, value.to_string()));
                }
                rest = r;
                if name == "script" || name == "style" {
                    let close = format!("</{name}>");
                    let (code, r) = rest.split_once(close.as_str()).unwrap_or((rest, ""));
                    if !code.is_empty() {
                        tree.push(NodeKind::Text, Some(id), "", code);
                    }
                    rest = r;
                } else if !VOID.contains(&name.as_str()) {
                    open.push(id);
                }
            } else {
                let end = rest.find('<').unwrap_or(rest.len());
                tree.push(NodeKind::Text, Some(parent), "", &rest[..end]);
                rest = &rest[end..];
            }
        }
        Box::new(tree)
    }
}

impl Tree for Plain {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn kind(&self, node: NodeId) -> NodeKind {
        self.0[node as usize].kind
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.0[node as usize].parent
    }
    fn next_sibling(&self, node: NodeId) -> Option<NodeId> {
        self.0[node as usize].next
    }
    fn prev_sibling(&self, node: NodeId) -> Option<NodeId> {
        self.0[node as usize].prev
    }
    fn end(&self, node: NodeId) -> NodeId {
        self.0[node as usize].end
    }
    fn name(&self, node: NodeId) -> &str {
        &self.0[node as usize].name
    }
    fn attribute_count(&self, node: NodeId) -> usize {
        self.0[node as usize].attributes.len()
    }
    fn attribute(&self, node: NodeId, index: usize) -> Option<(&str, &str)> {
        self.0[node as usize]
            .attributes
            .get(index)
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }
    fn text(&self, node: NodeId) -> &str {
        &self.0[node as usize].text
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

// ---- selectors --------------------------------------------------------------

struct Selectors;

/// One compound selector: a tag, classes, an id, attributes.
#[derive(Default)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attributes: Vec<(String, Option<String>)>,
}

/// A list of descendant chains of compounds.
struct Selector(Vec<Vec<Compound>>);

fn compound(text: &str) -> Result<Compound, String> {
    let mut c = Compound::default();
    let mut rest = text;
    let name_end = |s: &str| s.find(['.', '#', '[']).unwrap_or(s.len());
    let end = name_end(rest);
    if end > 0 && rest != "*" {
        c.tag = Some(rest[..end].to_ascii_lowercase());
    }
    rest = if rest == "*" { "" } else { &rest[end..] };
    while !rest.is_empty() {
        let (mark, after) = rest.split_at(1);
        match mark {
            "." | "#" => {
                let end = name_end(after);
                if end == 0 {
                    return Err(format!("selector {text:?}: a name is missing"));
                }
                if mark == "." {
                    c.classes.push(after[..end].to_string());
                } else {
                    c.id = Some(after[..end].to_string());
                }
                rest = &after[end..];
            }
            "[" => {
                let Some((inside, r)) = after.split_once(']') else {
                    return Err(format!("selector {text:?}: `[` is left open"));
                };
                let (name, value) = match inside.split_once('=') {
                    Some((n, v)) => (n, Some(v.trim_matches(['"', '\'']).to_string())),
                    None => (inside, None),
                };
                c.attributes.push((name.trim().to_ascii_lowercase(), value));
                rest = r;
            }
            _ => return Err(format!("selector {text:?}: the stand-in reads no `{mark}`")),
        }
    }
    Ok(c)
}

/// `selector` parted at its commas, those in brackets and quotes aside.
fn alternatives(selector: &str) -> Vec<&str> {
    let (mut depth, mut quote, mut from) = (0, None, 0);
    let mut parts = Vec::new();
    for (at, c) in selector.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth -= 1,
            (None, ',') if depth == 0 => {
                parts.push(&selector[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&selector[from..]);
    parts
}

impl CssEngine for Selectors {
    /// The alternatives of `selector` the stand-in reads; another finds nothing.
    fn compile(&self, selector: &str) -> Result<Box<dyn Css>, String> {
        let chains = alternatives(selector)
            .into_iter()
            // A `:not()` is passed over: the alternative is read without it.
            .map(|chain| chain.split(":not(").next().unwrap_or(chain))
            .filter(|chain| !chain.contains([':', '*', '>', '+', '~', '^', '$']))
            .filter_map(|chain| {
                chain
                    .split_whitespace()
                    .map(compound)
                    .collect::<Result<Vec<Compound>, String>>()
                    .ok()
            })
            .filter(|chain| !chain.is_empty())
            .collect();
        Ok(Box::new(Selector(chains)))
    }
}

fn is(tree: &dyn Tree, node: NodeId, c: &Compound) -> bool {
    tree.is_element(node)
        && c.tag.as_deref().is_none_or(|t| tree.name(node) == t)
        && c.id
            .as_deref()
            .is_none_or(|id| tree.attr(node, "id") == Some(id))
        && c.classes.iter().all(|class| {
            tree.attr(node, "class")
                .is_some_and(|v| v.split_whitespace().any(|token| token == class))
        })
        && c.attributes.iter().all(|(name, value)| {
            let found = tree.attr(node, name);
            match value {
                Some(v) => found == Some(v.as_str()),
                None => found.is_some(),
            }
        })
}

impl Css for Selector {
    fn select(&self, tree: &dyn Tree) -> Vec<NodeId> {
        (0..tree.len() as NodeId)
            .filter(|node| {
                self.0.iter().any(|chain| {
                    let (last, above) = chain.split_last().expect("a chain selects");
                    if !is(tree, *node, last) {
                        return false;
                    }
                    let mut up = tree.parent(*node);
                    for c in above.iter().rev() {
                        loop {
                            let Some(a) = up else { return false };
                            up = tree.parent(a);
                            if is(tree, a, c) {
                                break;
                            }
                        }
                    }
                    true
                })
            })
            .collect()
    }
}

// ---- expressions ------------------------------------------------------------

/// Expressions of nested function calls over strings and numbers.
struct Calls;

#[derive(Debug)]
enum Call {
    Text(String),
    Number(f64),
    Function(String, Vec<Call>),
}

struct Parsed(Call);

impl XPath for Parsed {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn call(source: &str) -> Result<(Call, &str), String> {
    let source = source.trim_start();
    let first = source.chars().next().ok_or("an expression ends early")?;
    if first == '\'' || first == '"' {
        let (text, rest) = source[1..]
            .split_once(first)
            .ok_or("a string is left open")?;
        return Ok((Call::Text(text.to_string()), rest));
    }
    if first.is_ascii_digit() {
        let end = source
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(source.len());
        let number = source[..end].parse().map_err(|_| "a number is misspelt")?;
        return Ok((Call::Number(number), &source[end..]));
    }
    let (name, mut rest) = source
        .split_once('(')
        .ok_or_else(|| format!("the stand-in reads only calls, strings and numbers: {source:?}"))?;
    let mut arguments = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(')') {
            return Ok((Call::Function(name.trim().to_string(), arguments), after));
        }
        let (argument, after) = call(rest)?;
        arguments.push(argument);
        rest = after.trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest);
    }
}

impl XPathEngine for Calls {
    fn compile(&self, expression: &str) -> Result<Box<dyn XPath>, String> {
        let (parsed, rest) = call(expression)?;
        if !rest.trim().is_empty() {
            return Err(format!("the stand-in reads one call: {rest:?} follows"));
        }
        Ok(Box::new(Parsed(parsed)))
    }

    fn reader<'t>(&self, tree: &'t dyn Tree) -> Box<dyn XPathReader + 't> {
        Box::new(Reader(tree))
    }
}

struct Reader<'t>(&'t dyn Tree);

struct Arguments<'a> {
    reader: &'a Reader<'a>,
    arguments: &'a [Call],
    functions: &'a dyn Functions,
}

fn text_of(tree: &dyn Tree, value: &Value) -> String {
    match value {
        Value::Text(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Flag(flag) => flag.to_string(),
        Value::Nodes(items) => match items.first() {
            Some(Item::Node(n)) if tree.kind(*n) == NodeKind::Text => tree.text(*n).to_string(),
            Some(Item::Node(n)) => (*n + 1..tree.end(*n)).map(|t| tree.text(t)).collect(),
            Some(Item::Attribute { owner, index }) => tree
                .attribute(*owner, *index as usize)
                .map_or(String::new(), |(_, v)| v.to_string()),
            None => String::new(),
        },
    }
}

impl Args for Arguments<'_> {
    fn len(&self) -> usize {
        self.arguments.len()
    }
    fn value(&self, index: usize) -> Result<Value, String> {
        self.reader.give(&self.arguments[index], self.functions)
    }
    fn text(&self, index: usize) -> Result<String, String> {
        Ok(text_of(self.reader.0, &self.value(index)?))
    }
    fn number(&self, index: usize) -> Result<f64, String> {
        Ok(match self.value(index)? {
            Value::Number(n) => n,
            other => text_of(self.reader.0, &other)
                .trim()
                .parse()
                .unwrap_or(f64::NAN),
        })
    }
}

impl Reader<'_> {
    fn give(&self, call: &Call, functions: &dyn Functions) -> Result<Value, String> {
        match call {
            Call::Text(text) => Ok(Value::Text(text.clone())),
            Call::Number(n) => Ok(Value::Number(*n)),
            Call::Function(name, arguments) => {
                let args = Arguments {
                    reader: self,
                    arguments,
                    functions,
                };
                match name.as_str() {
                    "not" => Ok(Value::Flag(!args.value(0)?.truth())),
                    "count" => Ok(Value::Number(args.value(0)?.nodes().len() as f64)),
                    _ => functions
                        .call(name, &args)
                        .unwrap_or_else(|| Err(format!("no function {name}()"))),
                }
            }
        }
    }
}

impl XPathReader for Reader<'_> {
    fn evaluate(
        &self,
        expression: &dyn XPath,
        _variables: &[(String, Scalar)],
        functions: &dyn Functions,
    ) -> Result<Value, String> {
        let Some(Parsed(call)) = expression.as_any().downcast_ref() else {
            return Err("the expression was compiled by another package".into());
        };
        self.give(call, functions)
    }
}
