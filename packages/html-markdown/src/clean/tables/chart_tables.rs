//! A chart drawn with boxes (charts.rs) written where it stands, as the walk meets its parts.

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use super::super::Builder;
use super::super::tree::{Grid, Id, Kind};
use super::charts::Place;
use super::unheaded;
use crate::read::Facts;

impl<'a> Builder<'_, 'a> {
    /// A part of a chart entered: whether what it holds is walked.
    pub(in crate::clean) fn chart_part(
        &mut self,
        node: NodeRef<'a, Node>,
        element: &'a Element,
        facts: Facts,
        place: Place,
    ) -> bool {
        match place {
            Place::Moved => false,
            Place::Tick => {
                self.space();
                self.enter_element(
                    node,
                    element,
                    Facts {
                        inline: true,
                        ..facts
                    },
                    false,
                )
            }
            Place::Chart(at) => {
                self.chart_table(at);
                false
            }
            Place::Group(at) => {
                self.group_table(at);
                false
            }
        }
    }

    /// A chart as a table (GFM's needs a header row).
    fn chart_table(&mut self, at: usize) {
        let chart = &self.tables.charts.charts[at];
        let named = chart.rows.iter().any(|row| row.name.is_some());
        let width = chart.rows.first().map_or(0, |row| row.values.len());
        let title = chart.value_title;
        let rows: Vec<_> = chart
            .rows
            .iter()
            .map(|row| (row.name, row.values.clone()))
            .collect();
        let mut held = Vec::new();
        let mut header = Vec::new();
        if named {
            header.push(Vec::new());
        }
        for _ in 0..width {
            header.push(self.chart_cell(title, &mut held));
        }
        let rows = rows
            .into_iter()
            .map(|(name, values)| {
                let mut row = Vec::new();
                if named {
                    row.push(self.chart_cell(name, &mut held));
                }
                for value in values {
                    row.push(self.chart_cell(Some(value), &mut held));
                }
                row
            })
            .collect();
        self.chart_grid(header, rows, &held);
    }

    /// Charts side by side as one table.
    fn group_table(&mut self, at: usize) {
        let charts = &self.tables.charts;
        let group = &charts.groups[at];
        let first = &charts.charts[group.charts[0]];
        let title = first.value_title;
        let names = group.names.clone();
        let rows: Vec<_> = first
            .rows
            .iter()
            .enumerate()
            .map(|(row, category)| {
                let values: Vec<_> = group
                    .charts
                    .iter()
                    .map(|&chart| {
                        charts.charts[chart]
                            .rows
                            .get(row)
                            .and_then(|row| row.values.first().copied())
                    })
                    .collect();
                (category.name, values)
            })
            .collect();
        if let Some(title) = title {
            let line = self.tree.append(self.current, Kind::Line);
            self.walk_into(title, line);
        }
        let mut held = Vec::new();
        let mut header = vec![Vec::new()];
        for name in names {
            header.push(self.chart_cell(Some(name), &mut held));
        }
        let rows = rows
            .into_iter()
            .map(|(name, values)| {
                let mut row = vec![self.chart_cell(name, &mut held)];
                for value in values {
                    row.push(self.chart_cell(value, &mut held));
                }
                row
            })
            .collect();
        self.chart_grid(header, rows, &held);
    }

    /// A chart's cell holding `source`'s content as one line; empty for none.
    fn chart_cell(&mut self, source: Option<NodeRef<'a, Node>>, held: &mut Vec<Id>) -> Vec<Id> {
        let Some(source) = source else {
            return Vec::new();
        };
        let line = self.tree.make(Kind::Line);
        self.walk_into(source, line);
        held.push(line);
        vec![line]
    }

    /// What an element holds walked into a node of the cleaned page.
    fn walk_into(&mut self, source: NodeRef<'a, Node>, node: Id) {
        let around = self.current;
        self.current = node;
        self.walk_within(source);
        self.current = around;
        self.tree.update_holds(node);
    }

    /// A chart's table, holding its cells, where the walk stands.
    fn chart_grid(&mut self, header: Vec<Vec<Id>>, rows: Vec<Vec<Vec<Id>>>, held: &[Id]) {
        let table = self
            .tree
            .append(self.current, Kind::Table(Box::new(Grid { header, rows })));
        self.tree.set_children(table, held);
        unheaded(&mut self.tree, table);
    }
}
