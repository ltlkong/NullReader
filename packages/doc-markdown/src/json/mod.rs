//! A JSON value written by its shape alone, whatever JSON it is, into the tree the one writer
//! writes.
//!
//! An object's values that fit on a line are a list of `- **key**: value`; each other value is a
//! section under its key as a heading, a level deeper for each level of the JSON (a bold line past
//! the sixth). An array of objects whose values each fit in a cell is a table, its columns their
//! keys in the order first met, and an array of arrays of such values a table with an empty header;
//! an array of values that fit on a line is a list; any other array a section for each item, headed
//! by its key and its place. A cell holds a value, an array of such values, an object that has an
//! address (`url`) or a text (`text`), or an object of one key whose value fits in one, written
//! `key: value`; one of several lines or longer than [`LONGEST_CELL`] is written below its table, as
//! a section headed by its row and column, the cell naming that heading. An object with an address
//! is its text linked to it; one with a text is that text, its links (`links`, objects with an
//! address and a text) linked where their text stands in it. A web address is a link; a text of
//! several lines keeps its lines; null is `null`, and an empty cell; an empty array or object is
//! [`NONE`]. Nothing is cut, and nothing reordered: an object's entries are written in the order
//! the document writes them, a key written twice as often as it is written.

#[cfg(test)]
#[path = "../../tests/unit/json/mod.rs"]
mod tests;

mod value;

use url::Url;

use crate::caller::{Stop, Stopped};
use crate::tree::{Grid, Id, Kind, NONE as NO_NODE, ROOT, Tree};
use crate::{Writing, write};
use value::{Json, Object};

/// The deepest heading Markdown writes; a key deeper is written as a bold line.
const DEEPEST_HEADING: usize = 6;

/// What an empty array or object is written as.
const NONE: &str = "none";

/// The longest an array of values is written on its key's line, its values joined by commas: a
/// line a reader takes in at once. A longer one is a list, a value a line.
const LONGEST_LINE: usize = 120;

/// The longest a cell is written in its table, in characters: about two sentences, what a reader
/// takes in beside its row's other cells. A longer one is written below the table.
const LONGEST_CELL: usize = 300;

/// What an array's items are headed by at the top, where no key names them.
const TOP_KEY: &str = "item";

/// Why a JSON document made no Markdown.
#[derive(Debug, thiserror::Error)]
pub enum JsonError {
    /// Told to stop ([`Writing::stop`]), before or after the document was read, or as it was
    /// written.
    #[error("the conversion was told to stop")]
    Stopped,
    /// The document does not parse as JSON.
    #[error("the JSON does not read")]
    Unread(#[source] serde_json::Error),
}

impl From<Stopped> for JsonError {
    fn from(_: Stopped) -> Self {
        JsonError::Stopped
    }
}

/// The Markdown of the JSON document `json` at `url` (what its glance names; none for one that
/// has no address), as `writing` says.
///
/// # Errors
/// [`JsonError::Stopped`] when `writing` stopped it; [`JsonError::Unread`] when `json` does not
/// parse.
///
/// # Examples
///
/// ```
/// use doc_markdown::{Writing, convert_json};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/teas.json").unwrap();
/// let json = r#"{
///     "teas": [{"price": 4, "name": "green"}, {"price": 5, "name": "black"}],
///     "shop": "Leaves"
/// }"#;
/// assert_eq!(
///     convert_json(json, Some(&url), &Writing::default())?,
///     "# teas\n\n| price | name |\n| --- | --- |\n| 4 | green |\n| 5 | black |\n\n- **shop**: Leaves"
/// );
/// # Ok::<(), doc_markdown::JsonError>(())
/// ```
pub fn convert_json(
    json: &str,
    url: Option<&Url>,
    writing: &Writing<'_>,
) -> Result<String, JsonError> {
    let stop = Stop::new(writing.stop);
    stop.now()?;
    let value: Json = serde_json::from_str(json).map_err(JsonError::Unread)?;
    stop.now()?;
    let mut walk = Walk {
        tree: Tree::new(),
        stop: &stop,
    };
    walk.blocks(ROOT, &value, 1, Label::Key(TOP_KEY))?;
    let mut tree = walk.tree;
    tree.update_holds_under(ROOT);
    stop.now()?;
    Ok(write::whole(&tree, url, writing, &stop)?)
}

/// What a section's heading or an array's items are named by: a key, or a key and a place.
#[derive(Clone, Copy)]
enum Label<'v> {
    Key(&'v str),
    /// A key and a place, from 1.
    Place(&'v str, usize),
}

impl Label<'_> {
    fn words(self) -> String {
        match self {
            Label::Key(key) => key.to_owned(),
            Label::Place(key, at) => format!("{key} {at}"),
        }
    }

    /// The key an array under it names its items by.
    fn key(self) -> String {
        match self {
            Label::Key(key) | Label::Place(key, _) => key.to_owned(),
        }
    }
}

/// The tree being built.
struct Walk<'v, 's> {
    tree: Tree<'v>,
    stop: &'s Stop<'s>,
}

impl<'v> Walk<'v, '_> {
    /// `value` as blocks, the last children of `parent`, its headings `depth` deep, its array's
    /// items headed by `label`.
    fn blocks(
        &mut self,
        parent: Id,
        value: &'v Json,
        depth: usize,
        label: Label<'_>,
    ) -> Result<(), Stopped> {
        self.stop.step()?;
        if empty(value) {
            let line = self.tree.append(parent, Kind::Block);
            self.tree.append(line, Kind::Words(NONE.to_owned()));
            return Ok(());
        }
        match value {
            Json::Array(items) => self.array(parent, items, depth, &label.key()),
            Json::Object(entries) => self.object(parent, entries, depth),
            Json::String(text) if text.contains('\n') => {
                let line = self.tree.append(parent, Kind::Block);
                for (at, part) in text.split('\n').enumerate() {
                    if at > 0 {
                        self.tree.append(line, Kind::Break);
                    }
                    self.tree
                        .append(line, Kind::Text(part.trim_end_matches('\r')));
                }
                Ok(())
            }
            _ => {
                let line = self.tree.append(parent, Kind::Block);
                self.scalar(line, value);
                Ok(())
            }
        }
    }

    /// An object's entries: each run of those that fit on a line a list, each other a section.
    fn object(&mut self, parent: Id, entries: &'v Object, depth: usize) -> Result<(), Stopped> {
        let mut list = NO_NODE;
        for (key, entry) in entries.iter() {
            self.stop.step()?;
            if fits_line(entry) {
                if list == NO_NODE {
                    list = self.tree.append(
                        parent,
                        Kind::List {
                            ordered: false,
                            start: 1,
                        },
                    );
                }
                let item = self.tree.append(list, Kind::Item);
                let strong = self.tree.append(item, Kind::Strong);
                self.tree.append(strong, Kind::Text(key));
                self.tree.append(item, Kind::Words(": ".to_owned()));
                self.line(item, entry);
                continue;
            }
            list = NO_NODE;
            self.heading(parent, key.clone(), depth);
            self.blocks(parent, entry, depth + 1, Label::Key(key))?;
        }
        Ok(())
    }

    /// An array's items: a table, a list, or a section for each item headed by `key` and its place.
    fn array(
        &mut self,
        parent: Id,
        items: &'v [Json],
        depth: usize,
        key: &str,
    ) -> Result<(), Stopped> {
        if let Some(table) = table_of(items) {
            return self.table(parent, &table, depth, key);
        }
        if items.iter().all(fits_line) {
            let list = self.tree.append(
                parent,
                Kind::List {
                    ordered: false,
                    start: 1,
                },
            );
            for item in items {
                self.stop.step()?;
                let node = self.tree.append(list, Kind::Item);
                self.line(node, item);
            }
            return Ok(());
        }
        for (at, item) in items.iter().enumerate() {
            let label = Label::Place(key, at + 1);
            self.heading(parent, label.words(), depth);
            self.blocks(parent, item, depth + 1, label)?;
        }
        Ok(())
    }

    /// A table of an array's values, its long cells written below it as sections headed by their
    /// row and column (`key 2 · column`), `depth` deep.
    fn table(
        &mut self,
        parent: Id,
        table: &Table<'v>,
        depth: usize,
        key: &str,
    ) -> Result<(), Stopped> {
        let node = self.tree.append(parent, Kind::Table(Box::default()));
        let header: Vec<Vec<Id>> = table
            .header
            .iter()
            .map(|&column| {
                let cell = self.tree.append(node, Kind::Span);
                self.tree.append(cell, Kind::Text(column));
                vec![cell]
            })
            .collect();
        let mut below: Vec<(String, &'v Json)> = Vec::new();
        let mut rows: Vec<Vec<Vec<Id>>> = Vec::with_capacity(table.rows.len());
        for (at, row) in table.rows.iter().enumerate() {
            self.stop.step()?;
            let mut cells = Vec::with_capacity(table.width);
            for column in 0..table.width {
                let value = row.get(column).copied().flatten();
                let Some(value) = value.filter(|value| !value.is_null()) else {
                    cells.push(Vec::new());
                    continue;
                };
                let cell = self.tree.append(node, Kind::Span);
                if long_cell(value) {
                    let named = table
                        .header
                        .get(column)
                        .map_or_else(|| (column + 1).to_string(), |name| (*name).to_owned());
                    let label = format!("{key} {} · {named}", at + 1);
                    self.tree.append(cell, Kind::Words(format!("see {label}")));
                    below.push((label, value));
                } else {
                    self.cell(cell, value);
                }
                cells.push(vec![cell]);
            }
            rows.push(cells);
        }
        let header = if header.is_empty() {
            vec![Vec::new(); table.width]
        } else {
            header
        };
        self.tree.get_mut(node).kind = Kind::Table(Box::new(Grid { header, rows }));
        for (label, value) in below {
            self.heading(parent, label.clone(), depth);
            self.blocks(parent, value, depth + 1, Label::Key(&label))?;
        }
        Ok(())
    }

    /// A key as a heading `depth` deep, or a bold line past the deepest.
    fn heading(&mut self, parent: Id, words: String, depth: usize) {
        let kind = match u8::try_from(depth) {
            Ok(level) if depth <= DEEPEST_HEADING => Kind::Heading(level),
            _ => Kind::BoldLine,
        };
        let heading = self.tree.append(parent, kind);
        self.tree.append(heading, Kind::Words(words));
    }

    /// A value that fits on a line ([`fits_line`]), written there.
    fn line(&mut self, parent: Id, value: &'v Json) {
        if empty(value) {
            self.tree.append(parent, Kind::Words(NONE.to_owned()));
            return;
        }
        match value {
            Json::Array(items) => self.joined(parent, items, Walk::scalar),
            Json::Object(entries) => self.text_object(parent, entries),
            _ => self.scalar(parent, value),
        }
    }

    /// A value that fits in a cell ([`fits_cell`]), written there.
    fn cell(&mut self, parent: Id, value: &'v Json) {
        match value {
            Json::Null => {}
            Json::Array(items) => self.joined(parent, items, Walk::cell),
            Json::Object(entries) if text_object(entries) => self.text_object(parent, entries),
            Json::Object(entries) => {
                if let Some((key, only)) = entries.iter().next() {
                    self.tree.append(parent, Kind::Text(key));
                    self.tree.append(parent, Kind::Words(": ".to_owned()));
                    self.cell(parent, only);
                }
            }
            _ => self.scalar(parent, value),
        }
    }

    /// Values written one after the other, parted by commas.
    fn joined(&mut self, parent: Id, items: &'v [Json], write: fn(&mut Self, Id, &'v Json)) {
        for (at, item) in items.iter().enumerate() {
            if at > 0 {
                self.tree.append(parent, Kind::Words(", ".to_owned()));
            }
            write(self, parent, item);
        }
    }

    /// A value that is no array or object: a web address as a link, null as `null`.
    fn scalar(&mut self, parent: Id, value: &'v Json) {
        match value {
            Json::String(text) if web_address(text) => {
                let link = self.tree.append(parent, Kind::Link(text.clone()));
                self.tree.append(link, Kind::Text(text));
            }
            Json::String(text) => {
                self.tree.append(parent, Kind::Text(text));
            }
            Json::Null => {
                self.tree.append(parent, Kind::Words("null".to_owned()));
            }
            Json::Bool(value) => {
                self.tree.append(parent, Kind::Words(value.to_string()));
            }
            Json::Number(number) => {
                self.tree.append(parent, Kind::Words(number.to_string()));
            }
            Json::Array(_) | Json::Object(_) => {}
        }
    }

    /// An object with an address or a text ([`text_object`]): its text linked to its address, or
    /// its text with its links linked in place, each where its text next stands in it; a link whose
    /// text is empty or not found there written after it.
    fn text_object(&mut self, parent: Id, entries: &'v Object) {
        let text = entries.get("text").and_then(Json::as_str);
        if let Some(address) = entries.get("url").and_then(Json::as_str) {
            let link = self.tree.append(parent, Kind::Link(address.to_owned()));
            let words = text.filter(|text| !text.is_empty()).unwrap_or(address);
            self.tree.append(link, Kind::Text(words));
            return;
        }
        let Some(mut rest) = text else {
            return;
        };
        let links = entries
            .get("links")
            .and_then(Json::as_array)
            .unwrap_or_default();
        let mut after: Vec<(&'v str, &'v str)> = Vec::new();
        for link in links {
            let Some(address) = link.get("url").and_then(Json::as_str) else {
                continue;
            };
            let words = link.get("text").and_then(Json::as_str).unwrap_or("");
            let Some(at) = (!words.is_empty()).then(|| rest.find(words)).flatten() else {
                after.push((words, address));
                continue;
            };
            self.tree.append(parent, Kind::Text(&rest[..at]));
            let node = self.tree.append(parent, Kind::Link(address.to_owned()));
            self.tree.append(node, Kind::Text(words));
            rest = &rest[at + words.len()..];
        }
        self.tree.append(parent, Kind::Text(rest));
        for (words, address) in after {
            self.tree.append(parent, Kind::Space);
            let node = self.tree.append(parent, Kind::Link(address.to_owned()));
            self.tree.append(
                node,
                Kind::Text(if words.is_empty() { address } else { words }),
            );
        }
    }
}

/// An array's values as a table: its header the columns' keys, in the order first met (none for
/// rows of arrays), and each row's value in each column.
struct Table<'v> {
    header: Vec<&'v str>,
    rows: Vec<Vec<Option<&'v Json>>>,
    width: usize,
}

/// An array as a table (the module's rule); none for one that is none.
fn table_of(items: &[Json]) -> Option<Table<'_>> {
    if items.is_empty() {
        return None;
    }
    let table = if items.iter().all(Json::is_array) {
        let rows: Vec<Vec<Option<&Json>>> = items
            .iter()
            .filter_map(Json::as_array)
            .map(|row| row.iter().map(Some).collect())
            .collect();
        let width = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        Table {
            header: Vec::new(),
            rows,
            width,
        }
    } else if items.iter().all(Json::is_object) {
        let mut header: Vec<&str> = Vec::new();
        for entries in items.iter().filter_map(Json::as_object) {
            for key in entries.keys() {
                if !header.contains(&key.as_str()) {
                    header.push(key);
                }
            }
        }
        let rows = items
            .iter()
            .filter_map(Json::as_object)
            .map(|entries| header.iter().map(|key| entries.get(key)).collect())
            .collect();
        let width = header.len().max(1);
        Table {
            header,
            rows,
            width,
        }
    } else {
        return None;
    };
    table
        .rows
        .iter()
        .flatten()
        .flatten()
        .all(|value| fits_cell(value))
        .then_some(table)
}

/// Whether an array or object is empty.
fn empty(value: &Json) -> bool {
    match value {
        Json::Array(items) => items.is_empty(),
        Json::Object(entries) => entries.is_empty(),
        _ => false,
    }
}

/// Whether a value is no array or object.
fn scalar(value: &Json) -> bool {
    !matches!(value, Json::Array(_) | Json::Object(_))
}

/// Whether a text is a web address a link can name.
fn web_address(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://"))
        && !text.contains(|c: char| c.is_whitespace() || c == '<' || c == '>')
}

/// Whether an object has an address (`url`) or a text (`text`), as text.
fn text_object(entries: &Object) -> bool {
    entries.get("url").is_some_and(Json::is_string)
        || entries.get("text").is_some_and(Json::is_string)
}

/// Whether a value is written on its key's line: an empty one, a value of one line, an array of
/// such values short enough, or an object with an address or a text.
fn fits_line(value: &Json) -> bool {
    match value {
        _ if empty(value) => true,
        Json::String(text) => !text.contains('\n'),
        Json::Array(items) => {
            items.iter().all(|item| scalar(item) && fits_line(item))
                && items
                    .iter()
                    .map(|item| written_length(item) + 2)
                    .sum::<usize>()
                    <= LONGEST_LINE + 2
        }
        Json::Object(entries) => text_object(entries),
        _ => true,
    }
}

/// Whether a value fits in a cell (the module's rule).
fn fits_cell(value: &Json) -> bool {
    match value {
        Json::Array(items) => !items.iter().any(Json::is_array) && items.iter().all(fits_cell),
        Json::Object(entries) if text_object(entries) => true,
        Json::Object(entries) => {
            entries.len() == 1 && entries.values().next().is_some_and(fits_cell)
        }
        _ => true,
    }
}

/// Whether a cell's value is written below its table: of several lines, or longer than
/// [`LONGEST_CELL`].
fn long_cell(value: &Json) -> bool {
    let mut length = 0;
    let mut left = vec![value];
    while let Some(value) = left.pop() {
        match value {
            Json::String(text) if text.contains('\n') => return true,
            Json::Array(items) => {
                length += items.len().saturating_sub(1) * 2;
                left.extend(items);
            }
            Json::Object(entries) => {
                for (key, entry) in entries.iter() {
                    if !matches!(key.as_str(), "url" | "text" | "links") || !text_object(entries) {
                        length += key.chars().count() + 2;
                    }
                    left.push(entry);
                }
            }
            other => length += written_length(other),
        }
        if length > LONGEST_CELL {
            return true;
        }
    }
    false
}

/// How many characters a value that is no array or object is written in.
fn written_length(value: &Json) -> usize {
    match value {
        Json::String(text) => text.chars().count(),
        Json::Null => 4,
        Json::Bool(value) => value.to_string().len(),
        Json::Number(number) => number.to_string().len(),
        Json::Array(_) | Json::Object(_) => 0,
    }
}
