//! A GFM table: its header row, the delimiter row, then a line per row.

use super::glance::{Counted, words_of};
use super::inline::{Mode, Words};
use super::references::Label;
use super::{Writer, add_lines};
use crate::clean::tree::{Grid, Id, Tree};

impl<'t> Writer<'t> {
    /// A table written, a blank line before it.
    pub(super) fn table(&mut self, tree: &'t Tree<'_>, grid: &'t Grid) {
        let header: Vec<Option<Words>> = grid
            .header
            .iter()
            .map(|cell| self.cell(tree, cell))
            .collect();
        let rows: Vec<Vec<Option<Words>>> = grid
            .rows
            .iter()
            .map(|row| row.iter().map(|cell| self.cell(tree, cell)).collect())
            .collect();
        self.request_gap(true);
        let mut text = String::new();
        let at = self.table_row(&header, &mut text);
        let delimiter = format!("|{}", " --- |".repeat(header.len()));
        self.line("", &delimiter);
        for row in &rows {
            self.table_row(row, &mut text);
        }
        if let Some(counted) = &mut self.counted {
            counted.push(Counted {
                at,
                words: words_of(&text),
                heading: None,
            });
        }
        self.end_block();
    }

    /// A cell's nodes written as one line, each apart from the next by a line break.
    fn cell(&mut self, tree: &'t Tree<'_>, nodes: &[Id]) -> Option<Words> {
        for &node in nodes {
            self.words.hard_break();
            add_lines(&mut self.words, tree, node);
        }
        self.finish_words(Mode::Cell)
    }

    /// A row of cells as a line; where it starts in what is written.
    fn table_row(&mut self, cells: &[Option<Words>], text: &mut String) -> usize {
        let mut line = String::from("|");
        let mut labels = Vec::new();
        for cell in cells {
            line.push(' ');
            if let Some(words) = cell {
                labels.extend(words.labels.iter().map(|label| Label {
                    at: line.len() + label.at,
                    number: label.number,
                }));
                line.push_str(&words.markdown);
                line.push(' ');
                text.push_str(&words.text);
                text.push('\n');
            }
            line.push('|');
        }
        let at = self.line("", &line);
        self.labels.extend(labels.into_iter().map(|label| Label {
            at: at + label.at,
            number: label.number,
        }));
        at
    }
}
