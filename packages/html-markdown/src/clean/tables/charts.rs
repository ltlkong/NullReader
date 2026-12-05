//! Charts drawn with plain boxes, recognised by structure alone and written as a table, a row per
//! category with its name and numbers.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ego_tree::{NodeId, NodeRef};
use regex::Regex;
use scraper::Node;

use super::view::{child_elements, own_words};
use crate::read::{IdMap, Reading};

/// Three: two boxes with a number each side by side are as often a pair of figures as a chart.
const MIN_CATEGORIES: usize = 3;

/// Three ticks make a scale: two numbers are as often a range drawn at a slider's ends.
const MIN_TICKS: usize = 3;

/// A short text, a chart's name, tick or title.
const SHORT_TEXT_WORDS: usize = 5;
const SHORT_TEXT_CHARACTERS: usize = 40;

/// A value label's text: a number with a sign, a currency mark, separators, a decimal part, and a
/// `%`, `‰` or currency mark after.
static VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[+\-−]?\p{Sc}?[0-9]+(?:[.,\x{a0}\x{2009}\x{202f}][0-9]+)*\s?(?:%|‰|\p{Sc})?$")
        .expect("a pattern")
});

type Element<'a> = NodeRef<'a, Node>;

/// A category of a chart: its name (none without names) and its values.
pub(super) struct Row<'a> {
    pub(super) name: Option<Element<'a>>,
    pub(super) values: Vec<Element<'a>>,
}

/// A chart drawn with boxes.
pub(super) struct Chart<'a> {
    /// The element whose children are the categories: the table stands in its place.
    pub(super) parent: Element<'a>,
    /// A row a category, in page order; every row named or none.
    pub(super) rows: Vec<Row<'a>>,
    /// The short text heading the value column, with one value a category.
    pub(super) value_title: Option<Element<'a>>,
    /// What the table writes that stands elsewhere (the names' group, the title): not written
    /// there.
    moved: Vec<Element<'a>>,
    /// The axis's ticks: written where they stand, on one line.
    ticks: Vec<Element<'a>>,
}

/// Charts side by side written as one table.
pub(super) struct Group<'a> {
    /// The charts, in page order: the table stands in the first's place.
    pub(super) charts: Vec<usize>,
    /// Each chart's name, in their order.
    pub(super) names: Vec<Element<'a>>,
    /// What holds the names: the table writes them, not it.
    names_group: Element<'a>,
}

/// What an element is to the charts.
#[derive(Clone, Copy)]
pub(in crate::clean) enum Place {
    /// A chart's parent: the chart's table in its place.
    Chart(usize),
    /// A group's first chart's parent: the group's table in its place.
    Group(usize),
    /// Written in a table: nothing where it stands.
    Moved,
    /// A tick: its words in its line.
    Tick,
}

/// A page's box charts.
#[derive(Default)]
pub(super) struct Charts<'a> {
    pub(super) charts: Vec<Chart<'a>>,
    pub(super) groups: Vec<Group<'a>>,
    places: IdMap<Place>,
}

impl<'a> Charts<'a> {
    /// The charts of a page, but those in a table written as a table.
    pub(super) fn of(reading: &Reading<'a>, kept: &mut dyn FnMut(Element<'a>) -> bool) -> Self {
        let mut found = Finder::new(reading);
        let charts = found.charts();
        if charts.is_empty() {
            return Self::default();
        }
        let groups = found.grouped(&charts);
        // A group is kept when each of its charts is; a chart of a group not kept is none.
        let mut kept_charts: Vec<bool> = charts.iter().map(|chart| kept(chart.parent)).collect();
        for group in &groups {
            if !group.charts.iter().all(|&at| kept_charts[at]) {
                for &at in &group.charts {
                    kept_charts[at] = false;
                }
            }
        }
        let mut this = Self::default();
        let mut index: HashMap<usize, usize> = HashMap::new();
        for (at, chart) in charts.into_iter().enumerate() {
            if kept_charts[at] {
                index.insert(at, this.charts.len());
                this.charts.push(chart);
            }
        }
        for group in groups {
            if let Some(charts) = group
                .charts
                .iter()
                .map(|at| index.get(at).copied())
                .collect::<Option<Vec<usize>>>()
            {
                this.groups.push(Group { charts, ..group });
            }
        }
        let grouped: HashSet<usize> = this
            .groups
            .iter()
            .flat_map(|group| group.charts.iter().copied())
            .collect();
        for (at, chart) in this.charts.iter().enumerate() {
            for tick in &chart.ticks {
                this.places.insert(tick.id(), Place::Tick);
            }
            for moved in &chart.moved {
                this.places.insert(moved.id(), Place::Moved);
            }
            if !grouped.contains(&at) {
                this.places.insert(chart.parent.id(), Place::Chart(at));
            }
        }
        for group in &this.groups {
            this.places.insert(group.names_group.id(), Place::Moved);
            for &chart in &group.charts[1..] {
                this.places
                    .insert(this.charts[chart].parent.id(), Place::Moved);
            }
        }
        for (at, group) in this.groups.iter().enumerate() {
            let first = this.charts[group.charts[0]].parent;
            this.places.insert(first.id(), Place::Group(at));
        }
        this
    }

    /// What an element is to the charts; none for most.
    pub(super) fn place(&self, element: Element<'_>) -> Option<Place> {
        if self.places.is_empty() {
            return None;
        }
        self.places.get(&element.id()).copied()
    }
}

/// Where a chart's names were found.
struct Found<'a> {
    group: Element<'a>,
    names: Vec<Element<'a>>,
    container: Element<'a>,
}

/// One reading of a page's box charts.
struct Finder<'r, 'a> {
    reading: &'r Reading<'a>,
    bars: HashSet<NodeId>,
    /// Each category's outermost element, with its value labels.
    categories: IdMap<Vec<Element<'a>>>,
    shows_words: IdMap<bool>,
    short_texts_alone: IdMap<bool>,
    ticks_by_container: IdMap<Vec<Element<'a>>>,
    worded_by_container: IdMap<Vec<Element<'a>>>,
    /// Where each chart's names were found, by the chart's place.
    found: Vec<Option<Found<'a>>>,
}

impl<'r, 'a> Finder<'r, 'a> {
    fn new(reading: &'r Reading<'a>) -> Self {
        let mut this = Self {
            reading,
            bars: HashSet::new(),
            categories: IdMap::default(),
            shows_words: IdMap::default(),
            short_texts_alone: IdMap::default(),
            ticks_by_container: IdMap::default(),
            worded_by_container: IdMap::default(),
            found: Vec::new(),
        };
        let bars: Vec<_> = reading
            .html
            .tree
            .root()
            .descendants()
            .filter(|&node| reading.draws_bar(node) && reading.shown(node))
            .collect();
        for bar in bars {
            if !this.has_shown_words(bar) {
                this.bars.insert(bar.id());
            }
        }
        this
    }

    fn shown(&self, node: Element<'_>) -> bool {
        self.reading.shown(node)
    }

    fn shown_children(&self, node: Element<'a>) -> Vec<Element<'a>> {
        child_elements(node)
            .map(|(child, _)| child)
            .filter(|&child| self.shown(child))
            .collect()
    }

    fn parent_of(node: Element<'a>) -> Option<Element<'a>> {
        node.parent().filter(|parent| parent.value().is_element())
    }

    /// Whether an element shows words: a text with words under it, outside what is not shown.
    fn has_shown_words(&mut self, root: Element<'a>) -> bool {
        if let Some(&known) = self.shows_words.get(&root.id()) {
            return known;
        }
        let mut found = false;
        let mut left = vec![root];
        while let Some(next) = left.pop() {
            if own_words(self.reading, next) {
                found = true;
                break;
            }
            left.extend(self.shown_children(next));
        }
        self.shows_words.insert(root.id(), found);
        found
    }

    /// The words shown under an element, white space collapsed, when they are short; none else.
    fn short_text_of(&self, root: Element<'a>) -> Option<String> {
        let mut text = String::new();
        let mut characters = 0;
        let mut left = vec![root];
        while let Some(next) = left.pop() {
            match next.value() {
                Node::Text(words) if self.reading.text_shown(next) => {
                    text.push_str(&words.text);
                    characters += words.text.chars().filter(|c| !c.is_whitespace()).count();
                    if characters > SHORT_TEXT_CHARACTERS {
                        return None;
                    }
                }
                Node::Element(_) => {
                    if next != root && !self.shown(next) {
                        continue;
                    }
                    let children: Vec<_> = next.children().collect();
                    left.extend(children.into_iter().rev());
                }
                _ => {}
            }
        }
        shortened(&text)
    }

    fn holds_bar(&self, element: Element<'a>) -> bool {
        element
            .descendants()
            .any(|inner| self.bars.contains(&inner.id()))
    }

    fn is_value_label(&self, element: Element<'a>) -> bool {
        self.short_text_of(element)
            .is_some_and(|text| VALUE.is_match(&text))
            && !self.holds_bar(element)
    }

    /// A category's value labels in page order; none for an element that is no category.
    fn value_labels_of(&mut self, category: Element<'a>) -> Option<Vec<Element<'a>>> {
        if own_words(self.reading, category) {
            return None;
        }
        let mut bars = 0;
        let mut labels = Vec::new();
        for child in self.shown_children(category) {
            if self.bars.contains(&child.id()) {
                bars += 1;
            } else if self.has_shown_words(child) {
                if self.is_value_label(child) {
                    labels.push(child);
                } else {
                    return None;
                }
            }
        }
        (bars > 0 && !labels.is_empty()).then_some(labels)
    }

    /// A category's outermost element: it, or the wrappers it alone stands in.
    fn unit_of(&self, category: Element<'a>) -> Element<'a> {
        let mut unit = category;
        while let Some(up) = Self::parent_of(unit) {
            if own_words(self.reading, up) || self.shown_children(up).len() != 1 {
                break;
            }
            unit = up;
        }
        unit
    }

    /// The charts, from the categories around the bars, in page order of their bars.
    fn charts(&mut self) -> Vec<Chart<'a>> {
        if self.bars.is_empty() {
            return Vec::new();
        }
        let mut parents: Vec<Element<'a>> = Vec::new();
        let mut seen: HashSet<NodeId> = HashSet::new();
        let bars: Vec<Element<'a>> = self
            .reading
            .html
            .tree
            .root()
            .descendants()
            .filter(|node| self.bars.contains(&node.id()))
            .collect();
        for bar in bars {
            let Some(category) = Self::parent_of(bar) else {
                continue;
            };
            let Some(labels) = self.value_labels_of(category) else {
                continue;
            };
            let unit = self.unit_of(category);
            self.categories.insert(unit.id(), labels);
            if let Some(parent) = Self::parent_of(unit)
                && seen.insert(parent.id())
            {
                parents.push(parent);
            }
        }
        let mut charts = Vec::new();
        for parent in parents {
            if let Some((chart, found)) = self.chart_under(parent) {
                charts.push(chart);
                self.found.push(found);
            }
        }
        charts
    }

    /// The chart whose categories are `parent`'s children.
    fn chart_under(&mut self, parent: Element<'a>) -> Option<(Chart<'a>, Option<Found<'a>>)> {
        if own_words(self.reading, parent) {
            return None;
        }
        let mut values: Vec<Vec<Element<'a>>> = Vec::new();
        for child in self.shown_children(parent) {
            if let Some(labels) = self.categories.get(&child.id()) {
                values.push(labels.clone());
            } else if self.has_shown_words(child) {
                return None;
            }
        }
        let width = values.first().map_or(0, Vec::len);
        if values.len() < MIN_CATEGORIES || values.iter().any(|labels| labels.len() != width) {
            return None;
        }
        let Some(found) = self.names_of(parent, values.len()) else {
            let rows = values
                .into_iter()
                .map(|values| Row { name: None, values })
                .collect();
            let chart = Chart {
                parent,
                rows,
                value_title: None,
                moved: Vec::new(),
                ticks: Vec::new(),
            };
            return Some((chart, None));
        };
        let rows = values
            .into_iter()
            .zip(&found.names)
            .map(|(values, &name)| Row {
                name: Some(name),
                values,
            })
            .collect();
        let ticks = self.ticks_in(found.container);
        let value_title = if width == 1 {
            self.title_of(parent, &found, &ticks)
        } else {
            None
        };
        let mut moved = vec![found.group];
        moved.extend(value_title);
        let chart = Chart {
            parent,
            rows,
            value_title,
            moved,
            ticks,
        };
        Some((chart, Some(found)))
    }

    /// The charts that stand side by side, each group one table.
    fn grouped(&mut self, charts: &[Chart<'a>]) -> Vec<Group<'a>> {
        let mut around: Vec<(Element<'a>, Vec<usize>)> = Vec::new();
        for (at, chart) in charts.iter().enumerate() {
            let Some(up) = Self::parent_of(chart.parent) else {
                continue;
            };
            match around.iter_mut().find(|(element, _)| *element == up) {
                Some((_, members)) => members.push(at),
                None => around.push((up, vec![at])),
            }
        }
        let mut groups = Vec::new();
        for (up, members) in around {
            if members.len() > 1
                && let Some(group) = self.group_of(up, charts, &members)
            {
                groups.push(group);
            }
        }
        groups
    }

    /// Charts whose parents are children of `around` as one table.
    fn group_of(
        &mut self,
        around: Element<'a>,
        charts: &[Chart<'a>],
        members: &[usize],
    ) -> Option<Group<'a>> {
        let first = self.found[members[0]].as_ref()?;
        let (found_group, container) = (first.group, first.container);
        if !self.side_by_side(around, charts, members) || !self.alike(charts, members) {
            return None;
        }
        let (names_group, names) =
            self.group_names_of(around, charts, members, found_group, container)?;
        Some(Group {
            charts: members.to_vec(),
            names,
            names_group,
        })
    }

    /// Whether the charts' parents stand one after another among `around`'s children showing words.
    fn side_by_side(
        &mut self,
        around: Element<'a>,
        charts: &[Chart<'a>],
        members: &[usize],
    ) -> bool {
        let worded: Vec<Element<'a>> = self
            .shown_children(around)
            .into_iter()
            .filter(|&child| self.has_shown_words(child))
            .collect();
        let Some(first) = worded
            .iter()
            .position(|&child| child == charts[members[0]].parent)
        else {
            return false;
        };
        members
            .iter()
            .enumerate()
            .all(|(at, &chart)| worded.get(first + at) == Some(&charts[chart].parent))
    }

    /// Whether the charts can share one table.
    fn alike(&self, charts: &[Chart<'a>], members: &[usize]) -> bool {
        let names_of = |chart: &Chart<'a>| -> Vec<Option<String>> {
            chart
                .rows
                .iter()
                .map(|row| row.name.and_then(|name| self.short_text_of(name)))
                .collect()
        };
        let first = &charts[members[0]];
        let names = names_of(first);
        members.iter().all(|&at| {
            let chart = &charts[at];
            self.found[at].is_some()
                && chart.value_title == first.value_title
                && chart.rows.iter().all(|row| row.values.len() == 1)
                && names_of(chart) == names
                && chart.rows.len() == names.len()
        })
    }

    /// The charts' own names: the nearest shown sibling showing words before or after the charts,
    /// else before or after each element around them up to where their names were found, holding as
    /// many short texts as there are charts and not their names' group.
    fn group_names_of(
        &mut self,
        around: Element<'a>,
        charts: &[Chart<'a>],
        members: &[usize],
        found_group: Element<'a>,
        container: Element<'a>,
    ) -> Option<(Element<'a>, Vec<Element<'a>>)> {
        let mut start = charts[members[0]].parent;
        let mut end = charts[*members.last()?].parent;
        let mut level = Some(around);
        while let Some(at) = level {
            let siblings = self.shown_children(at);
            let start_at = siblings.iter().position(|&sibling| sibling == start);
            let end_at = siblings.iter().position(|&sibling| sibling == end);
            let before = siblings[..start_at.unwrap_or(siblings.len().saturating_sub(1))]
                .iter()
                .rev()
                .copied()
                .find(|&sibling| self.has_shown_words(sibling));
            let after = siblings[end_at.map_or(0, |at| at + 1)..]
                .iter()
                .copied()
                .find(|&sibling| self.has_shown_words(sibling));
            for group in [before, after].into_iter().flatten() {
                if group != found_group
                    && let Some(names) = self.names_in(group, members.len())
                {
                    return Some((group, names));
                }
            }
            if at == container {
                return None;
            }
            start = at;
            end = at;
            level = Self::parent_of(at);
        }
        None
    }

    /// The names of a chart's `count` categories.
    fn names_of(&mut self, parent: Element<'a>, count: usize) -> Option<Found<'a>> {
        let mut branch = parent;
        let mut level = Self::parent_of(parent);
        while let Some(at) = level {
            let siblings = self.shown_children(at);
            let end = siblings
                .iter()
                .position(|&sibling| sibling == branch)
                .unwrap_or(siblings.len().saturating_sub(1));
            let group = siblings[..end]
                .iter()
                .rev()
                .copied()
                .find(|&sibling| self.has_shown_words(sibling));
            if let Some(group) = group
                && let Some(names) = self.names_in(group, count)
            {
                return Some(Found {
                    group,
                    names,
                    container: at,
                });
            }
            if !self.shows_short_texts_alone(at, branch) {
                return None;
            }
            branch = at;
            level = Self::parent_of(at);
        }
        None
    }

    /// The children of `group` showing words when they are `count` short texts holding no bar.
    fn names_in(&mut self, group: Element<'a>, count: usize) -> Option<Vec<Element<'a>>> {
        if own_words(self.reading, group) || self.holds_bar(group) {
            return None;
        }
        let names: Vec<Element<'a>> = self
            .shown_children(group)
            .into_iter()
            .filter(|&child| self.has_shown_words(child))
            .collect();
        (names.len() == count && names.iter().all(|&name| self.short_text_of(name).is_some()))
            .then_some(names)
    }

    /// The shown elements under `root` with words of their own, in page order, `root` among them.
    fn worded_under(&self, root: Element<'a>) -> Vec<Element<'a>> {
        let mut found = Vec::new();
        let mut left = vec![root];
        while let Some(next) = left.pop() {
            if own_words(self.reading, next) {
                found.push(next);
            }
            let children = self.shown_children(next);
            left.extend(children.into_iter().rev());
        }
        found
    }

    /// Whether every shown element under `level` with words of its own shows a short text by them
    /// alone, `branch` aside.
    fn shows_short_texts_alone(&mut self, level: Element<'a>, branch: Element<'a>) -> bool {
        if let Some(&alone) = self.short_texts_alone.get(&level.id()) {
            return alone;
        }
        let reading = self.reading;
        let alone = own_words_are_short(reading, level)
            && self
                .shown_children(level)
                .into_iter()
                .filter(|&child| child != branch)
                .all(|child| {
                    self.worded_under(child)
                        .into_iter()
                        .all(|worded| own_words_are_short(reading, worded))
                });
        self.short_texts_alone.insert(level.id(), alone);
        alone
    }

    /// Whether an element is a category or lies in one, up to `container`.
    fn is_in_category(&self, element: Element<'a>, container: Element<'a>) -> bool {
        let mut at = Some(element);
        while let Some(up) = at {
            if up == container {
                return false;
            }
            if self.categories.contains_key(&up.id()) {
                return true;
            }
            at = Self::parent_of(up);
        }
        false
    }

    /// A chart's ticks in its container.
    fn ticks_in(&mut self, container: Element<'a>) -> Vec<Element<'a>> {
        if let Some(known) = self.ticks_by_container.get(&container.id()) {
            return known.clone();
        }
        let mut ticks: Vec<Element<'a>> = Vec::new();
        for element in container.descendants() {
            if !element.value().is_element() {
                continue;
            }
            if self.is_in_category(element, container)
                || !self.shown(element)
                || !self.is_value_label(element)
                || ticks.iter().any(|&tick| is_within(element, tick))
            {
                continue;
            }
            if self.reading.placed(element) {
                ticks.push(element);
            }
        }
        if ticks.len() < MIN_TICKS {
            ticks.clear();
        }
        self.ticks_by_container
            .insert(container.id(), ticks.clone());
        ticks
    }

    /// A chart's value column's title.
    fn title_of(
        &mut self,
        parent: Element<'a>,
        found: &Found<'a>,
        ticks: &[Element<'a>],
    ) -> Option<Element<'a>> {
        let container = found.container;
        if !self.worded_by_container.contains_key(&container.id()) {
            let worded = self.worded_under(container);
            self.worded_by_container.insert(container.id(), worded);
        }
        let mut before = Vec::new();
        for &element in &self.worded_by_container[&container.id()] {
            if is_within(element, parent) {
                break;
            }
            if is_within(element, found.group) || ticks.iter().any(|&tick| is_within(element, tick))
            {
                continue;
            }
            if !self.is_in_category(element, container) {
                before.push(element);
            }
        }
        match before.as_slice() {
            [title] if self.short_text_of(*title).is_some() => Some(*title),
            _ => None,
        }
    }
}

/// Whether `element` is `around` or lies in it.
fn is_within(element: Element<'_>, around: Element<'_>) -> bool {
    element.ancestors().any(|up| up == around) || element == around
}

/// A text's words, white space collapsed, when they are `SHORT_TEXT_WORDS` or fewer.
fn shortened(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    (words.len() <= SHORT_TEXT_WORDS).then(|| words.join(" "))
}

/// Whether an element's own words, those of no element in it, are short; true for none.
fn own_words_are_short(reading: &Reading<'_>, element: Element<'_>) -> bool {
    let mut own = String::new();
    for child in element.children() {
        match child.value() {
            Node::Text(text) if reading.text_shown(child) => own.push_str(&text.text),
            Node::Element(_) => own.push(' '),
            _ => {}
        }
    }
    own.chars().filter(|c| !c.is_whitespace()).count() <= SHORT_TEXT_CHARACTERS
        && shortened(&own).is_some()
}
