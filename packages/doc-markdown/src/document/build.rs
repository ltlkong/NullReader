//! `anydoc`'s model of a document turned into the tree the writer writes, node by node: its text
//! borrowed, never copied, and nothing serialised and read again.

use std::collections::{HashMap, HashSet};

use anydoc::model::{
    Block, CellSlot, Document, ImageSource, Inline, LinkTarget, List, MarkerKind, Table, TableKind,
    inlines_are_empty,
};
use url::Url;

use crate::address::{link_address, web_address, written_form};
use crate::caller::{Stop, Stopped};
use crate::tree::{Grid, Id, Kind, ROOT, Tree};

/// The deepest heading Markdown writes: a deeper outline level is written as it.
const DEEPEST_HEADING: u8 = 6;

/// What a displayed formula's code block is marked as: math, as GitHub reads one.
const MATH: &str = "math";

/// The tree of `document`, at `url`: its blocks, then its notes, numbered as its text first names
/// them, as an ordered list after a rule.
pub(super) fn tree<'d>(
    document: &'d Document,
    url: Option<&Url>,
    stop: &Stop<'_>,
) -> Result<Tree<'d>, Stopped> {
    let mut build = Build {
        tree: Tree::new(),
        url,
        notes: numbered(document),
        stop,
    };
    build.blocks(ROOT, &document.blocks, None)?;
    let mut notes: Vec<(usize, &[Block])> = document
        .notes
        .iter()
        .filter_map(|note| {
            let number = *build.notes.get(note.id.as_str())?;
            Some((number, note.blocks.as_slice()))
        })
        .collect();
    notes.sort_by_key(|(number, _)| *number);
    notes.dedup_by_key(|(number, _)| *number);
    if !notes.is_empty() {
        build.tree.append(ROOT, Kind::Rule);
        let list = build.tree.append(
            ROOT,
            Kind::List {
                ordered: true,
                start: 1,
            },
        );
        for (_, blocks) in notes {
            let item = build.tree.append(list, Kind::Item);
            build.blocks(item, blocks, None)?;
        }
    }
    let mut tree = build.tree;
    tree.update_holds_under(ROOT);
    Ok(tree)
}

/// The notes that hold something, numbered from 1 in the order the text first refers to them, those
/// it never refers to after, in their order; a note's first definition is the one numbered.
fn numbered(document: &Document) -> HashMap<&str, usize> {
    let held: HashSet<&str> = document
        .notes
        .iter()
        .filter(|note| !note.blocks.iter().all(blank))
        .map(|note| note.id.as_str())
        .collect();
    let mut numbers: HashMap<&str, usize> = HashMap::new();
    let mut number = |id: &str| {
        if let Some(&id) = held.get(id) {
            let next = numbers.len() + 1;
            numbers.entry(id).or_insert(next);
        }
    };
    let mut left: Vec<&Block> = document.blocks.iter().rev().collect();
    while let Some(block) = left.pop() {
        let mut within: Vec<&Block> = Vec::new();
        let mut runs: Vec<&Inline> = Vec::new();
        match block {
            Block::Heading { content, .. } | Block::Paragraph(content) => {
                runs.extend(content.iter().rev());
            }
            Block::List(list) => within.extend(list.items.iter().flat_map(|item| &item.blocks)),
            Block::Table(table) => {
                for slot in table.grid.iter().flatten() {
                    if let CellSlot::Origin(cell) = slot {
                        within.extend(&cell.blocks);
                    }
                }
            }
            Block::BlockQuote(blocks) => within.extend(blocks),
            Block::CodeBlock { .. } | Block::Rule | Block::Math(_) => {}
        }
        while let Some(inline) = runs.pop() {
            match inline {
                Inline::NoteRef(id) => number(id),
                Inline::Link { content, .. } => runs.extend(content.iter().rev()),
                _ => {}
            }
        }
        left.extend(within.into_iter().rev());
    }
    for note in &document.notes {
        number(&note.id);
    }
    numbers
}

/// Whether a block shows nothing: a paragraph of no content.
fn blank(block: &Block) -> bool {
    matches!(block, Block::Paragraph(inlines) if inlines_are_empty(inlines))
}

/// The tree being built.
struct Build<'d, 'u, 's> {
    tree: Tree<'d>,
    /// What the document's relative addresses are resolved against; none for a document with no
    /// address, whose relative addresses are written as they stand.
    url: Option<&'u Url>,
    /// Each note's number.
    notes: HashMap<&'d str, usize>,
    stop: &'s Stop<'s>,
}

impl<'d> Build<'d, '_, '_> {
    /// `blocks` as the last children of `parent`, `label` (a list item's own marker) before the
    /// first.
    fn blocks(
        &mut self,
        parent: Id,
        blocks: &'d [Block],
        mut label: Option<String>,
    ) -> Result<(), Stopped> {
        for block in blocks {
            self.stop.step()?;
            self.block(parent, block, label.take())?;
        }
        if let Some(label) = label {
            let line = self.tree.append(parent, Kind::Block);
            self.tree.append(line, Kind::Words(label));
        }
        Ok(())
    }

    fn block(
        &mut self,
        parent: Id,
        block: &'d Block,
        label: Option<String>,
    ) -> Result<(), Stopped> {
        if let Some(label) = &label
            && !matches!(block, Block::Paragraph(_))
        {
            let line = self.tree.append(parent, Kind::Block);
            self.tree.append(line, Kind::Words(label.clone()));
        }
        match block {
            Block::Heading { level, content, .. } => {
                let level = (*level).clamp(1, DEEPEST_HEADING);
                let heading = self.tree.append(parent, Kind::Heading(level));
                self.inlines(heading, content);
            }
            Block::Paragraph(content) => {
                let paragraph = self.tree.append(parent, Kind::Block);
                if let Some(label) = label {
                    self.tree.append(paragraph, Kind::Words(label));
                    self.tree.append(paragraph, Kind::Space);
                }
                self.inlines(paragraph, content);
            }
            Block::List(list) => self.list(parent, list)?,
            Block::Table(table) => self.table(parent, table)?,
            Block::BlockQuote(blocks) => {
                let quote = self.tree.append(parent, Kind::Quote);
                self.blocks(quote, blocks, None)?;
            }
            Block::CodeBlock { lang, text } => {
                self.tree.append(
                    parent,
                    Kind::Code {
                        code: text.trim_end_matches(['\n', '\r']).to_owned(),
                        language: lang.clone(),
                    },
                );
            }
            Block::Rule => {
                self.tree.append(parent, Kind::Rule);
            }
            Block::Math(tex) => {
                self.tree.append(
                    parent,
                    Kind::Code {
                        code: tex.trim().to_owned(),
                        language: Some(MATH.to_owned()),
                    },
                );
            }
        }
        Ok(())
    }

    /// A list: numbered when its marks are numbers Markdown writes (decimal, none of its own),
    /// else a bullet list, each item opening with the mark it shows (`iv.`, `b.`, `1-a)`).
    fn list(&mut self, parent: Id, list: &'d List) -> Result<(), Stopped> {
        if list.items.is_empty() {
            return Ok(());
        }
        let numbered = list.marker == MarkerKind::Decimal
            && list.items.iter().all(|item| item.marker_label.is_none());
        let start = u32::try_from(list.start).unwrap_or(u32::MAX);
        let node = self.tree.append(
            parent,
            Kind::List {
                ordered: numbered,
                start,
            },
        );
        for (at, item) in list.items.iter().enumerate() {
            let label = match (&item.marker_label, list.marker) {
                (Some(label), _) => Some(label.clone()),
                _ if numbered => None,
                (None, MarkerKind::Bullet) => None,
                (None, marker) => Some(marker.label(list.start.saturating_add(at as u64))),
            };
            let item_node = self.tree.append(node, Kind::Item);
            self.blocks(item_node, &item.blocks, label)?;
        }
        Ok(())
    }

    /// A table on the writer's grid: its header the cells of its header rows, column by column, a
    /// cell that spans a column standing in each; its other rows' spanned places empty. A layout
    /// table of one cell is that cell's blocks.
    fn table(&mut self, parent: Id, table: &'d Table) -> Result<(), Stopped> {
        if table.kind == TableKind::Layout && table.is_single_cell() {
            if let Some(CellSlot::Origin(cell)) = table.grid.first().and_then(|row| row.first()) {
                self.blocks(parent, &cell.blocks, None)?;
            }
            return Ok(());
        }
        let columns = table.grid.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return Ok(());
        }
        let node = self.tree.append(parent, Kind::Table(Box::default()));
        let mut cells: HashMap<(usize, usize), Id> = HashMap::new();
        for (row, slots) in table.grid.iter().enumerate() {
            for (column, slot) in slots.iter().enumerate() {
                if let CellSlot::Origin(cell) = slot {
                    let holder = self.tree.append(node, Kind::Block);
                    self.blocks(holder, &cell.blocks, None)?;
                    cells.insert((row, column), holder);
                }
            }
        }
        let origin = |row: usize, column: usize| -> Option<Id> {
            match table.grid.get(row)?.get(column)? {
                CellSlot::Origin(_) => cells.get(&(row, column)).copied(),
                CellSlot::Covered {
                    origin_row,
                    origin_col,
                } => cells.get(&(*origin_row, *origin_col)).copied(),
            }
        };
        let header_rows = table.header_rows.min(table.grid.len());
        let header: Vec<Vec<Id>> = (0..columns)
            .map(|column| {
                let mut heads: Vec<Id> = Vec::new();
                for row in 0..header_rows {
                    if let Some(head) = origin(row, column)
                        && !heads.contains(&head)
                    {
                        heads.push(head);
                    }
                }
                heads
            })
            .collect();
        let rows: Vec<Vec<Vec<Id>>> = (header_rows..table.grid.len())
            .map(|row| {
                (0..columns)
                    .map(|column| match table.grid[row].get(column) {
                        Some(CellSlot::Origin(_)) => {
                            cells.get(&(row, column)).copied().into_iter().collect()
                        }
                        _ => Vec::new(),
                    })
                    .collect()
            })
            .collect();
        self.tree.get_mut(node).kind = Kind::Table(Box::new(Grid { header, rows }));
        Ok(())
    }

    /// `inlines` as the last children of `parent`.
    fn inlines(&mut self, parent: Id, inlines: &'d [Inline]) {
        for inline in inlines {
            self.inline(parent, inline);
        }
    }

    fn inline(&mut self, parent: Id, inline: &'d Inline) {
        match inline {
            Inline::Text { text, style } => {
                let mut at = parent;
                if style.bold {
                    at = self.tree.append(at, Kind::Strong);
                }
                if style.italic {
                    at = self.tree.append(at, Kind::Emphasis);
                }
                if style.code {
                    at = self.tree.append(at, Kind::InlineCode);
                }
                self.tree.append(at, Kind::Text(text.as_str()));
            }
            Inline::Link { content, target } => {
                let address = match target {
                    LinkTarget::External(written) | LinkTarget::Relative(written) => {
                        written_form(written, self.url, link_address)
                    }
                    LinkTarget::Anchor(_) => None,
                };
                let kind = match address {
                    Some(address) => Kind::Link(address),
                    None => Kind::Span,
                };
                let link = self.tree.append(parent, kind);
                self.inlines(link, content);
            }
            Inline::Image { alt, source } => {
                let address = match source {
                    ImageSource::External(written) => written_form(written, self.url, web_address),
                    ImageSource::Asset(_) | ImageSource::Unavailable => None,
                };
                match address {
                    Some(address) => {
                        self.tree.append(
                            parent,
                            Kind::Image {
                                src: address,
                                alt: alt.clone(),
                            },
                        );
                    }
                    // An image with no address to name is what its alternative text says.
                    None => {
                        self.tree.append(parent, Kind::Text(alt.as_str()));
                    }
                }
            }
            Inline::Anchor(_) => {}
            Inline::NoteRef(id) => {
                if let Some(number) = self.notes.get(id.as_str()) {
                    let sup = self.tree.append(parent, Kind::Sup);
                    self.tree.append(sup, Kind::Words(number.to_string()));
                }
            }
            Inline::LineBreak => {
                self.tree.append(parent, Kind::Break);
            }
            Inline::Math(tex) => {
                let tex = tex.trim();
                if !tex.is_empty() {
                    self.tree.append(
                        parent,
                        Kind::InlineHtml {
                            markup: format!("${}$", dollars_escaped(tex)),
                            text: tex.to_owned(),
                        },
                    );
                }
            }
            Inline::Checkbox(checked) => {
                let mark = if *checked { "[x]" } else { "[ ]" };
                self.tree.append(parent, Kind::Words(mark.to_owned()));
                self.tree.append(parent, Kind::Space);
            }
        }
    }
}

/// A formula's source with each `$` it does not escape itself escaped, so that none ends it early.
fn dollars_escaped(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len());
    let mut backslashes = 0;
    for c in tex.chars() {
        if c == '$' && backslashes % 2 == 0 {
            out.push('\\');
        }
        out.push(c);
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
    }
    out
}
