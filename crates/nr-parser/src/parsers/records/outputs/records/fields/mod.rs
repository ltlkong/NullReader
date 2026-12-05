//! Field extraction for item lists.

pub(crate) mod align;
pub(crate) mod naming;
pub(crate) mod slots;

use crate::parsers::records::outputs::records::shape::{Field, FieldKind, NamedBy, Record, Value};
use naming::{ColumnSpec, markup_hint, name_columns};
use page_reading::{Dom, Item};
use slots::{Slot, item_slots};

/// Most records emitted per list.
pub(crate) const MAX_RECORDS: usize = 500;

/// Fields present in fewer records than this share are one-off content rather than part of the
/// template.
pub(crate) const MIN_FIELD_PRESENCE: f64 = 0.1;

/// Most fields per list; templates rarely have more than a dozen.
pub(crate) const MAX_FIELDS: usize = 40;

/// Average text a main link needs before it also serves as the title.
pub(crate) const MIN_TITLE_LINK_CHARS: usize = 12;

/// Columns of values, one row per record, ready to name and emit.
pub(crate) struct Columns {
    pub kinds: Vec<FieldKind>,
    pub names: Vec<(String, NamedBy)>,
    /// `values[col][row]`
    pub values: Vec<Vec<Option<Value>>>,
    pub rows: usize,
}

impl Columns {
    /// Drop sparse and empty columns, cap the count, emit fields + records.
    pub(crate) fn finish(self) -> (Vec<Field>, Vec<Record>) {
        let rows = self.rows.max(1);
        let mut fields = Vec::new();
        let mut kept = Vec::new();
        for (c, ((kind, (name, named_by)), values)) in self
            .kinds
            .into_iter()
            .zip(self.names)
            .zip(&self.values)
            .enumerate()
        {
            let present = values.iter().filter(|v| v.is_some()).count();
            if present == 0
                || (present as f64) < MIN_FIELD_PRESENCE * rows as f64
                || fields.len() >= MAX_FIELDS
            {
                continue;
            }
            let share = (present as f64 / rows as f64 * 100.0).round() / 100.0;
            fields.push(Field {
                name,
                kind,
                named_by,
                present: share,
            });
            kept.push(c);
        }
        let records = (0..self.rows)
            .map(|r| {
                Record(
                    fields
                        .iter()
                        .zip(&kept)
                        .map(|(f, &c)| (f.name.clone(), self.values[c][r].clone()))
                        .collect(),
                )
            })
            .collect();
        (fields, records)
    }
}

/// Where a column's first slot came from.
#[derive(Clone, Copy)]
struct Origin {
    node: usize,
    member: usize,
    in_heading: bool,
    repeated: bool,
}

struct Column {
    kind: FieldKind,
    origin: Origin,
    values: Vec<Option<Value>>,
}

impl Column {
    fn present(&self) -> usize {
        self.values.iter().filter(|v| v.is_some()).count()
    }

    fn mean_text(&self) -> f64 {
        let texts: Vec<usize> = self
            .values
            .iter()
            .flatten()
            .map(|v| v.text().chars().count())
            .collect();
        if texts.is_empty() {
            0.0
        } else {
            texts.iter().sum::<usize>() as f64 / texts.len() as f64
        }
    }
}

pub(crate) fn from_items(dom: &Dom<'_>, items: &[Item]) -> (Vec<Field>, Vec<Record>) {
    let items = &items[..items.len().min(MAX_RECORDS)];
    let rows = items.len();
    let slots: Vec<Vec<Slot>> = items.iter().map(|item| item_slots(dom, item)).collect();
    let keys: Vec<Vec<u64>> = slots
        .iter()
        .map(|s| s.iter().map(|slot| slot.key).collect())
        .collect();
    let alignment = align::align(&keys);

    let mut columns: Vec<Option<Column>> = (0..alignment.columns).map(|_| None).collect();
    for (r, (item_slots, row)) in slots.into_iter().zip(&alignment.rows).enumerate() {
        for (slot, col) in item_slots.into_iter().zip(row) {
            let Some(c) = *col else { continue };
            let column = columns[c].get_or_insert_with(|| Column {
                kind: slot.kind,
                origin: Origin {
                    node: slot.node,
                    member: slot.member,
                    in_heading: slot.in_heading,
                    repeated: slot.repeated,
                },
                values: vec![None; rows],
            });
            column.values[r] = Some(slot.value);
        }
    }
    let min_present = (MIN_FIELD_PRESENCE * rows as f64).ceil().max(1.0) as usize;
    let mut columns: Vec<Column> = columns
        .into_iter()
        .flatten()
        .filter(|c| c.present() >= min_present)
        .collect();

    if let Some(m) = main_link(&columns) {
        drop_duplicate_links(&mut columns, m);
    }
    let main = main_link(&columns);
    let mut hints: Vec<Option<String>> = columns
        .iter()
        .map(|c| markup_hint(dom, c.origin.node, c.origin.member))
        .collect();

    // Title: a heading; else the main link's text when the markup calls it the title or it is long
    // enough to be one.
    let mut main_col = main;
    if !columns.iter().any(|c| c.kind == FieldKind::Title) {
        let title_link = main.filter(|&m| {
            hints[m].as_deref() == Some("title")
                || columns[m].mean_text() >= MIN_TITLE_LINK_CHARS as f64
        });
        let title_text = (0..columns.len())
            .find(|&i| columns[i].kind == FieldKind::Text && hints[i].as_deref() == Some("title"));
        if let Some(m) = title_link {
            let values = columns[m]
                .values
                .iter()
                .map(|v| v.as_ref().map(|v| Value::Text(v.text().to_string())))
                .collect();
            let origin = columns[m].origin;
            columns.insert(
                m,
                Column {
                    kind: FieldKind::Title,
                    origin,
                    values,
                },
            );
            hints.insert(m, None);
            main_col = Some(m + 1);
        } else if let Some(t) = title_text {
            columns[t].kind = FieldKind::Title;
        }
    }

    let specs: Vec<ColumnSpec> = columns
        .iter()
        .enumerate()
        .map(|(i, c)| ColumnSpec {
            kind: c.kind,
            hint: hints[i].take(),
            main_link: Some(i) == main_col,
        })
        .collect();
    let names = name_columns(&specs);
    let (kinds, values) = columns.into_iter().map(|c| (c.kind, c.values)).unzip();
    Columns {
        kinds,
        names,
        values,
        rows,
    }
    .finish()
}

/// The item's main link: the one inside its heading, else the most present link with the most text.
fn main_link(columns: &[Column]) -> Option<usize> {
    let links = || {
        (0..columns.len())
            .filter(|&i| columns[i].kind == FieldKind::Link && !columns[i].origin.repeated)
    };
    links()
        .filter(|&i| columns[i].origin.in_heading)
        .max_by_key(|&i| columns[i].present())
        .or_else(|| {
            links().max_by(|&a, &b| {
                let score = |i: usize| columns[i].present() as f64 * columns[i].mean_text();
                score(a).total_cmp(&score(b)).then(b.cmp(&a))
            })
        })
}

/// Links that go where the main link goes in every record (the image link of a card) add nothing.
fn drop_duplicate_links(columns: &mut Vec<Column>, main: usize) {
    let main_urls: Vec<Option<String>> = columns[main]
        .values
        .iter()
        .map(|v| v.as_ref().and_then(|v| v.url()).map(str::to_string))
        .collect();
    let mut i = 0;
    columns.retain(|c| {
        let keep = i == main
            || c.kind != FieldKind::Link
            || c.values.iter().zip(&main_urls).any(|(v, m)| match v {
                Some(v) => v.url() != m.as_deref(),
                None => false,
            });
        i += 1;
        keep
    });
}

#[cfg(test)]
#[path = "../../../../../../tests/unit/parsers/records/outputs/records/fields/mod.rs"]
mod tests;
