//! Tables: decided from markup, then the cleaned cells are placed once the table is left.

mod chart_tables;
mod charts;
mod comparisons;
mod definitions;
mod figures;
mod grid;
mod parts;
mod read;
mod rows;
mod view;

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use super::tree::{Grid, Id, Kind, NONE, Tree};
use crate::read::elements::html_tag;
use crate::read::{IdMap, Reading};
use charts::{Charts, Place};
use read::{Cell, Read};
use rows::Items;
use view::{View, child_elements, drawn, own_words, written};

pub(super) use parts::is_table;

/// Elements a GFM cell cannot hold, with a table: a form's fields are controls, not lines of a
/// value.
const NOT_CELL_BLOCKS: [&str; 1] = ["form"];

/// How a table is written.
enum Plan<'a> {
    /// As a GFM table.
    Gfm(Read<'a>),
    /// As the list of items its rows lay out.
    Items(Read<'a>, Items),
}

/// What the readers of tables keep of a page.
pub(super) struct Tables<'a> {
    view: View,
    /// The feature rows under the elements read as comparison cards.
    feature_rows: comparisons::FeatureRows<'a>,
    /// The page's box charts.
    charts: Charts<'a>,
    /// Whether the page holds a definition list: else no run of them.
    has_lists: bool,
    /// Each element asked of, by whether runs of its children are written as tables.
    holds_runs: IdMap<bool>,
}

/// The runs of an element's children written as tables.
struct Runs<'a> {
    definitions: Vec<definitions::Run<'a>>,
    comparisons: Vec<comparisons::Run<'a>>,
    figures: Vec<figures::Run<'a>>,
}

impl Runs<'_> {
    fn is_empty(&self) -> bool {
        self.definitions.is_empty() && self.comparisons.is_empty() && self.figures.is_empty()
    }
}

/// Where the cleaned nodes of the page's elements are, under the node of what is being put (a
/// table).
pub(super) struct Made<'m> {
    pub(super) nodes: &'m IdMap<Id>,
    pub(super) root: Id,
}

impl Made<'_> {
    /// The node an element under `root` was cleaned into, if any: one that still stands under
    /// `root`.
    fn node_of(&self, tree: &Tree<'_>, element: NodeRef<'_, Node>) -> Option<Id> {
        let node = *self.nodes.get(&element.id())?;
        let mut at = node;
        while at != self.root {
            if at as usize >= tree.len() as usize || at == NONE {
                return None;
            }
            at = tree.get(at).parent;
        }
        Some(node)
    }

    /// The nodes each cell of a grid was cleaned into, by its place among the grid's cells.
    fn cells_of(&self, tree: &Tree<'_>, read: &Read<'_>) -> Vec<Vec<Id>> {
        read.grid
            .cells
            .iter()
            .map(|cell: &Cell<'_>| {
                cell.elements
                    .iter()
                    .filter_map(|&element| self.node_of(tree, element))
                    .collect()
            })
            .collect()
    }
}

impl<'a> Tables<'a> {
    /// What the readers of tables keep of a page, its box charts read.
    pub(super) fn new(reading: &Reading<'a>) -> Self {
        let mut this = Self {
            view: View::default(),
            feature_rows: comparisons::FeatureRows::default(),
            charts: Charts::default(),
            has_lists: reading.html.tree.root().descendants().any(|node| {
                node.value()
                    .as_element()
                    .is_some_and(|element| html_tag(element) == "dl")
            }),
            holds_runs: IdMap::default(),
        };
        let charts = Charts::of(reading, &mut |parent| {
            let table = std::iter::once(parent)
                .chain(parent.ancestors())
                .find(|node| node.value().as_element().is_some_and(is_table));
            table.is_none_or(|table| !matches!(this.plan(reading, table), Some(Plan::Gfm(_))))
        });
        this.charts = charts;
        this
    }

    /// What an element is to the page's box charts; none for most.
    pub(super) fn chart_place(&self, element: NodeRef<'_, Node>) -> Option<Place> {
        self.charts.place(element)
    }

    /// Whether an element is a chart's tick: its words in its line, apart.
    pub(super) fn is_tick(&self, element: NodeRef<'_, Node>) -> bool {
        matches!(self.charts.place(element), Some(Place::Tick))
    }

    /// An element left, its node `made.root`, before its own rules.
    pub(super) fn runs_left(
        &mut self,
        reading: &Reading<'a>,
        tree: &mut Tree<'a>,
        made: &Made<'_>,
        parent: NodeRef<'a, Node>,
    ) -> Vec<(Id, usize)> {
        let runs = self.runs_of(reading, parent);
        self.holds_runs.insert(parent.id(), !runs.is_empty());
        if runs.is_empty() {
            return Vec::new();
        }
        let mut tables = Vec::new();
        for run in &runs.definitions {
            if let Some(table) = definition_written(tree, made, run) {
                tables.push((table, run.items.len()));
            }
        }
        for run in &runs.comparisons {
            comparison_written(tree, made, run);
        }
        for run in &runs.figures {
            figure_written(tree, made, run);
        }
        tree.update_holds(made.root);
        tables
    }

    /// Whether runs of an element's children are written as tables.
    fn holds_runs(&mut self, reading: &Reading<'a>, element: NodeRef<'a, Node>) -> bool {
        if let Some(&holds) = self.holds_runs.get(&element.id()) {
            return holds;
        }
        let holds = !self.runs_of(reading, element).is_empty();
        self.holds_runs.insert(element.id(), holds);
        holds
    }

    /// The runs of an element's children read as tables.
    fn runs_of(&mut self, reading: &Reading<'a>, parent: NodeRef<'a, Node>) -> Runs<'a> {
        let mut runs = Runs {
            definitions: Vec::new(),
            comparisons: Vec::new(),
            figures: Vec::new(),
        };
        if !written(reading, parent)
            || child_elements(parent)
                .filter(|&(child, _)| written(reading, child))
                .nth(1)
                .is_none()
        {
            return runs;
        }
        if self.has_lists {
            runs.definitions = definitions::runs_in(reading, &mut self.view, parent);
            runs.definitions
                .retain(|run| self.is_writable(reading, &run.read));
        }
        let mut listed: Vec<_> = runs
            .definitions
            .iter()
            .flat_map(|run| run.items.iter().map(ego_tree::NodeRef::id))
            .collect();
        runs.comparisons =
            comparisons::runs_in(reading, &mut self.view, &mut self.feature_rows, parent);
        runs.comparisons
            .retain(|run| run.items.iter().all(|item| !listed.contains(&item.id())));
        listed.extend(
            runs.comparisons
                .iter()
                .flat_map(|run| run.items.iter().map(ego_tree::NodeRef::id)),
        );
        runs.figures = figures::runs_in(reading, &mut self.view, parent);
        runs.figures.retain(|run| {
            run.items
                .iter()
                .all(|item| !listed.contains(&item.item.id()) && !self.holds_chart(item.item))
        });
        runs
    }

    /// Whether a chart drawn with boxes, or a part of one, stands in an element.
    fn holds_chart(&self, element: NodeRef<'_, Node>) -> bool {
        element
            .descendants()
            .any(|node| self.charts.place(node).is_some())
    }

    /// A table left, its node `made.root`: what it holds put as it is written.
    pub(super) fn table_left(
        &mut self,
        reading: &Reading<'a>,
        tree: &mut Tree<'a>,
        made: &Made<'_>,
        table: NodeRef<'a, Node>,
    ) {
        let Some(plan) = self.plan(reading, table) else {
            return;
        };
        let captions: Vec<Id> = parts::captions(table, reading)
            .into_iter()
            .filter_map(|caption| made.node_of(tree, caption))
            .collect();
        let written = match &plan {
            Plan::Gfm(read) => {
                let cells = made.cells_of(tree, read);
                gfm(tree, read, &cells, captions)
            }
            Plan::Items(read, items) => {
                let cells = made.cells_of(tree, read);
                let mut written = captions;
                written.extend(items_written(tree, items, &cells));
                written
            }
        };
        tree.set_children(made.root, &written);
        tree.update_holds(made.root);
    }

    /// How a table is written; none for its blocks.
    fn plan(&mut self, reading: &Reading<'a>, table: NodeRef<'a, Node>) -> Option<Plan<'a>> {
        let element = table.value().as_element().expect("an element");
        if html_tag(element) == "table" && parts::is_layout(table, element) {
            return None;
        }
        let read = parts::read(table, reading);
        let items = rows::items_of(
            &read,
            &mut ItemCells {
                view: &mut self.view,
                reading,
                read: &read,
            },
        );
        if let Some(items) = items {
            return Some(Plan::Items(read, items));
        }
        if !self.is_writable(reading, &read) || !Self::holds_all_shown(reading, table, &read) {
            return None;
        }
        Some(Plan::Gfm(read))
    }

    /// Whether a read table can be written as a GFM table.
    fn is_writable(&mut self, reading: &Reading<'a>, read: &Read<'a>) -> bool {
        let headed = read.is_headed();
        for row in &read.grid.rows[read.title_rows()..] {
            for &slot in row {
                let Some(cell) = grid::starting(slot) else {
                    continue;
                };
                let mut lines = 0;
                for &element in &read.grid.cells[cell].elements {
                    if self.holds_unwritable_block(reading, element) {
                        return false;
                    }
                    lines += self.view.lines_in(reading, element);
                }
                if !headed && lines > 1 {
                    return false;
                }
            }
        }
        true
    }

    /// Whether a read table's grid holds all the table shows.
    fn holds_all_shown(reading: &Reading<'_>, table: NodeRef<'_, Node>, read: &Read<'_>) -> bool {
        let mut held: Vec<NodeRef<'_, Node>> = Vec::new();
        for row in &read.grid.rows {
            for &slot in row {
                if let Some(cell) = grid::starting(slot) {
                    held.extend(&read.grid.cells[cell].elements);
                }
            }
        }
        if held.is_empty() || own_words(reading, table) {
            return false;
        }
        held.extend(parts::captions(table, reading));
        let held: std::collections::HashSet<_> = held.iter().map(ego_tree::NodeRef::id).collect();
        let mut left: Vec<NodeRef<'_, Node>> =
            child_elements(table).map(|(child, _)| child).collect();
        while let Some(node) = left.pop() {
            if held.contains(&node.id()) || !drawn(reading, node) {
                continue;
            }
            let element = node.value().as_element().expect("an element");
            if html_tag(element) == "img" || own_words(reading, node) {
                return false;
            }
            left.extend(child_elements(node).map(|(child, _)| child));
        }
        true
    }

    /// Whether a cell's element holds a block no GFM cell holds.
    fn holds_unwritable_block(&mut self, reading: &Reading<'a>, cell: NodeRef<'a, Node>) -> bool {
        if self.holds_runs(reading, cell) {
            return true;
        }
        let mut left: Vec<NodeRef<'a, Node>> =
            child_elements(cell).map(|(child, _)| child).collect();
        while let Some(node) = left.pop() {
            if !drawn(reading, node) {
                continue;
            }
            let element: &Element = node.value().as_element().expect("an element");
            if is_table(element)
                || NOT_CELL_BLOCKS.contains(&html_tag(element))
                || self.holds_runs(reading, node)
            {
                return true;
            }
            left.extend(child_elements(node).map(|(child, _)| child));
        }
        false
    }
}

/// A table's cells as its items are read (rows.rs).
struct ItemCells<'v, 'r, 'a> {
    view: &'v mut View,
    reading: &'r Reading<'a>,
    read: &'r Read<'a>,
}

impl rows::CellReading for ItemCells<'_, '_, '_> {
    fn shows(&mut self, cell: usize) -> bool {
        self.read.grid.cells[cell]
            .elements
            .iter()
            .any(|&element| self.view.holds_content(self.reading, element))
    }

    fn words_of(&mut self, cell: usize) -> String {
        let first = self.read.grid.cells[cell].elements[0];
        self.view
            .words_up_to(self.reading, first, rows::NUMBER_MOST_CHARACTERS)
            .unwrap_or("")
            .to_owned()
    }
}

/// Whether nodes show anything: words, or an image.
fn shows(tree: &Tree<'_>, nodes: &[Id]) -> bool {
    nodes.iter().any(|&node| tree.shows_words(node))
}

/// A read table as a GFM table, after `before` (its captions).
fn gfm(tree: &mut Tree<'_>, read: &Read<'_>, cells: &[Vec<Id>], before: Vec<Id>) -> Vec<Id> {
    let mut written = before;
    for row in &read.grid.rows[..read.title_rows()] {
        if let Some(slot) = row[0] {
            written.extend(&cells[slot.cell]);
        }
    }
    let header: Vec<Vec<Id>> = read
        .column_headers()
        .into_iter()
        .map(|heads| {
            heads
                .into_iter()
                .flat_map(|cell| cells[cell].iter().copied())
                .collect()
        })
        .collect();
    let body: Vec<Vec<Vec<Id>>> = read.grid.rows[read.header_rows..]
        .iter()
        .map(|row| {
            row.iter()
                .map(|&slot| grid::starting(slot).map_or_default(|cell| cells[cell].clone()))
                .collect()
        })
        .collect();
    if body.is_empty() && header.iter().all(Vec::is_empty) {
        return written;
    }
    let (header, rows) = without_empty_lines(tree, header, body);
    if let [head] = header.as_slice()
        && !shows(tree, head)
    {
        for row in rows {
            let cell = tree.make(Kind::Block);
            tree.set_children(cell, &row[0]);
            unheaded(tree, cell);
            written.push(cell);
        }
        return written;
    }
    let mut held: Vec<Id> = Vec::new();
    for &node in header.iter().chain(rows.iter().flatten()).flatten() {
        if !held.contains(&node) {
            held.push(node);
        }
    }
    let table = tree.make(Kind::Table(Box::new(Grid { header, rows })));
    tree.set_children(table, &held);
    unheaded(tree, table);
    written.push(table);
    written
}

/// A table's header and rows less the rows that show nothing (a spacer row) and the columns that
/// show nothing under an empty head (a column of vote arrows).
fn without_empty_lines(
    tree: &Tree<'_>,
    header: Vec<Vec<Id>>,
    rows: Vec<Vec<Vec<Id>>>,
) -> (Vec<Vec<Id>>, Vec<Vec<Vec<Id>>>) {
    let filled: Vec<Vec<Vec<Id>>> = rows
        .iter()
        .filter(|row| row.iter().any(|cell| shows(tree, cell)))
        .cloned()
        .collect();
    let kept: Vec<bool> = (0..header.len())
        .map(|at| shows(tree, &header[at]) || filled.iter().any(|row| shows(tree, &row[at])))
        .collect();
    if !kept.contains(&true) {
        let rows = if filled.is_empty() { rows } else { filled };
        return (header, rows);
    }
    let keep = |cells: Vec<Vec<Id>>| -> Vec<Vec<Id>> {
        cells
            .into_iter()
            .zip(&kept)
            .filter(|&(_, &kept)| kept)
            .map(|(cell, _)| cell)
            .collect()
    };
    let rows = filled.into_iter().map(keep).collect();
    (keep(header), rows)
}

/// A table's items laid out in rows as a list.
fn items_written(tree: &mut Tree<'_>, items: &Items, cells: &[Vec<Id>]) -> Vec<Id> {
    let mut written = Vec::new();
    let mut list = NONE;
    let line_of = |tree: &mut Tree<'_>, rows: &[Vec<usize>]| {
        let line = tree.make(Kind::Line);
        let mut parts: Vec<Id> = Vec::new();
        for row in rows {
            let shown: Vec<&Vec<Id>> = row
                .iter()
                .map(|&cell| &cells[cell])
                .filter(|nodes| shows(tree, nodes))
                .collect();
            if shown.is_empty() {
                continue;
            }
            if !parts.is_empty() {
                parts.push(tree.make(Kind::Words(" — ".to_owned())));
            }
            for (at, cell) in shown.into_iter().enumerate() {
                if at > 0 {
                    parts.push(tree.make(Kind::Space));
                }
                parts.extend(cell);
            }
        }
        tree.set_children(line, &parts);
        unheaded(tree, line);
        line
    };
    for part in &items.parts {
        match part {
            rows::Part::Item(item) => {
                if list == NONE {
                    list = tree.make(Kind::List {
                        ordered: items.ordered,
                        start: item.number.unwrap_or(1),
                    });
                    written.push(list);
                }
                let line = line_of(tree, &item.rows);
                let node = tree.append(list, Kind::Item);
                tree.set_children(node, &[line]);
                tree.update_holds(node);
            }
            rows::Part::Row(cells) => {
                if list != NONE {
                    tree.update_holds(list);
                    list = NONE;
                }
                written.push(line_of(tree, std::slice::from_ref(cells)));
            }
        }
    }
    if list != NONE {
        tree.update_holds(list);
    }
    written
}

/// A run of definition lists written where its first item stands, as a data table is (`gfm`).
fn definition_written(
    tree: &mut Tree<'_>,
    made: &Made<'_>,
    run: &definitions::Run<'_>,
) -> Option<Id> {
    let items: Vec<Id> = run
        .items
        .iter()
        .filter_map(|&item| made.node_of(tree, item))
        .collect();
    let &first = items.first()?;
    let cells = made.cells_of(tree, &run.read);
    for &list in &run.lists {
        let Some(node) = made.node_of(tree, list) else {
            continue;
        };
        let mut up = tree.get(node).parent;
        tree.unlink(node);
        while up != made.root && up != NONE {
            tree.update_holds(up);
            up = tree.get(up).parent;
        }
    }
    let mark = tree.make(Kind::Block);
    tree.replace_with(first, &[mark]);
    let written = gfm(tree, &run.read, &cells, Vec::new());
    tree.replace_with(mark, &written);
    for item in items {
        if tree.get(item).parent == made.root {
            tree.unlink(item);
        }
    }
    written
        .iter()
        .copied()
        .find(|&node| matches!(tree.kind(node), Kind::Table(_)))
}

/// A run of cards written where its first card stands.
fn comparison_written(tree: &mut Tree<'_>, made: &Made<'_>, run: &comparisons::Run<'_>) {
    let items: Vec<Option<Id>> = run
        .items
        .iter()
        .map(|&item| made.node_of(tree, item))
        .collect();
    let Some(first) = items.iter().copied().flatten().next() else {
        return;
    };
    let features: Vec<Id> = run
        .features
        .iter()
        .flatten()
        .filter_map(|&row| made.node_of(tree, row))
        .collect();
    for row in features {
        let mut up = tree.get(row).parent;
        tree.unlink(row);
        while up != made.root && up != NONE {
            tree.update_holds(up);
            up = tree.get(up).parent;
        }
    }
    let mut held: Vec<Id> = items.iter().copied().flatten().collect();
    let mut header = vec![Vec::new()];
    header.extend(
        items
            .iter()
            .map(|item| item.map_or_default(|node| vec![node])),
    );
    let mut cell = |tree: &mut Tree<'_>, words: &str| -> Vec<Id> {
        if words.is_empty() {
            return Vec::new();
        }
        let node = tree.make(Kind::Words(words.to_owned()));
        held.push(node);
        vec![node]
    };
    let rows: Vec<Vec<Vec<Id>>> = run
        .rows
        .iter()
        .map(|row| row.iter().map(|words| cell(tree, words)).collect())
        .collect();
    let table = tree.make(Kind::Table(Box::new(Grid { header, rows })));
    tree.replace_with(first, &[table]);
    tree.set_children(table, &held);
    unheaded(tree, table);
}

/// A run of figure items written where its first item stands.
fn figure_written(tree: &mut Tree<'_>, made: &Made<'_>, run: &figures::Run<'_>) {
    let items: Vec<Id> = run
        .items
        .iter()
        .filter_map(|item| made.node_of(tree, item.item))
        .collect();
    let Some(&first) = items.first() else {
        return;
    };
    let mut held = Vec::new();
    let mut line = |tree: &mut Tree<'_>, parts: Vec<Id>, href: Option<&String>| -> Vec<Id> {
        if parts.is_empty() {
            return Vec::new();
        }
        let line = tree.make(Kind::Line);
        tree.set_children(line, &parts);
        tree.update_holds(line);
        let node = match href {
            Some(href) => {
                let link = tree.make(Kind::Link(href.clone()));
                tree.set_children(link, &[line]);
                tree.update_holds(link);
                link
            }
            None => line,
        };
        held.push(node);
        vec![node]
    };
    let rows: Vec<Vec<Vec<Id>>> = run
        .items
        .iter()
        .map(|item| {
            let label: Vec<Id> = made.node_of(tree, item.label).into_iter().collect();
            let value: Vec<Id> = item
                .value
                .iter()
                .filter_map(|&part| made.node_of(tree, part))
                .collect();
            vec![
                line(tree, label, item.href.as_ref()),
                line(tree, value, None),
            ]
        })
        .collect();
    let table = tree.make(Kind::Table(Box::new(Grid {
        header: vec![Vec::new(), Vec::new()],
        rows,
    })));
    tree.replace_with(first, &[table]);
    tree.set_children(table, &held);
    for item in items.into_iter().skip(1) {
        if tree.get(item).parent == made.root {
            tree.unlink(item);
        }
    }
    unheaded(tree, table);
}

/// A list holding tables written for runs of its items.
pub(super) fn list_parted(tree: &mut Tree<'_>, list: Id, tables: &[(Id, usize)]) {
    let Kind::List { ordered, start } = *tree.kind(list) else {
        return;
    };
    let mut written = Vec::new();
    let mut numbered: u32 = 0;
    let mut pending = Vec::new();
    let write_items =
        |tree: &mut Tree<'_>, pending: &mut Vec<Id>, written: &mut Vec<Id>, numbered: &mut u32| {
            if pending.is_empty() {
                return;
            }
            let part = tree.make(Kind::List {
                ordered,
                start: start.saturating_add(*numbered),
            });
            tree.set_children(part, pending);
            pending.clear();
            super::lists::written(tree, part);
            let items = tree.children(part).len();
            if items > 0 {
                written.push(part);
                *numbered = numbered.saturating_add(u32::try_from(items).unwrap_or(u32::MAX));
            }
        };
    for child in tree.children(list) {
        match tables.iter().find(|(table, _)| *table == child) {
            Some(&(table, items)) => {
                write_items(tree, &mut pending, &mut written, &mut numbered);
                written.push(table);
                numbered = numbered.saturating_add(u32::try_from(items).unwrap_or(u32::MAX));
            }
            None => pending.push(child),
        }
    }
    write_items(tree, &mut pending, &mut written, &mut numbered);
    tree.get_mut(list).kind = Kind::Block;
    tree.set_children(list, &written);
    tree.update_holds(list);
}

/// The headings under a node made blocks.
fn unheaded(tree: &mut Tree<'_>, id: Id) {
    let mut left = vec![id];
    while let Some(node) = left.pop() {
        if matches!(tree.kind(node), Kind::Heading(_)) {
            tree.get_mut(node).kind = Kind::Block;
        }
        left.extend(tree.children(node));
    }
    update_holds_under(tree, id);
}

/// What each node under `id` holds, read again from the leaves up.
fn update_holds_under(tree: &mut Tree<'_>, id: Id) {
    let mut order = Vec::new();
    let mut left = vec![id];
    while let Some(node) = left.pop() {
        order.push(node);
        left.extend(tree.children(node));
    }
    for node in order.into_iter().rev() {
        tree.update_holds(node);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/clean/tables/mod.rs"]
mod tests;
