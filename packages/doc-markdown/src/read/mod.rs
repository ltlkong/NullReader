//! Reading the page: decoded and parsed once, then one walk decides for each element what it shows,
//! whether it is inline (rows.rs, style, tag).

mod dividers;
pub(crate) mod elements;
mod folded;
mod forms;
mod frames;
mod head;
mod ids;
pub(crate) mod items;
mod lines;
pub(crate) mod math;
pub(crate) mod names;
mod pagination;
mod prices;
mod rows;
mod shadow;
mod shown;
mod stretched;
pub(crate) mod style;
pub(crate) mod svg;
mod touching;

use std::collections::{HashMap, HashSet};

use ego_tree::{NodeId, NodeRef};
use scraper::{Html, Node};
use url::Url;

pub(crate) use forms::follows_its_label;
pub(crate) use frames::holds_frame;
pub use frames::{html_as_written, read_frames};
pub use head::Head;
pub(crate) use ids::{IdMap, IdSet};
pub(crate) use prices::PricePart;
pub(crate) use shadow::{draw_shadow_roots, is_shadow_root};
pub(crate) use shown::shown;

use crate::address::image_written;
use crate::caller::{Chosen, Element, LeaveOut, Reason, Stop, Stopped};
use crate::cascade::{Cascade, Flow, Layout};
use crate::parsed::ParsedPage;
use crate::text::holds_words;
use elements::{Display, default_display, html_tag, is_defined_by_html};
use forms::{DropDown, Forms};
use rows::Rows;
use stretched::Stretched;

/// What the page shows of an element.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum State {
    /// Shown and written.
    Shown,
    /// Not on the page: by its tag, its markup or the caller.
    Hidden,
    /// On the page but not written: what the caller leaves out as a notice or the page's frame.
    Out,
}

/// What the reading knows of an element.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Facts {
    pub(crate) state: State,
    /// It runs within its line.
    pub(crate) inline: bool,
    /// It is or stands in code (`code`, `pre`, `kbd`, `samp`).
    pub(crate) in_code: bool,
    /// Its own words are not drawn (`visibility: hidden`), though an element in it is (cascade/).
    pub(crate) words_hidden: bool,
    /// Its own style draws it as a box of its own beside the words around it.
    pub(crate) boxed: bool,
    /// Its own style says whether it runs within its line.
    pub(crate) flow_set: bool,
}

/// The fewest shown images of one address with no alternative text for that image to be decoration.
const REPEATED_IMAGE_LEAST: usize = 3;

/// The page read.
pub(crate) struct Reading<'a> {
    pub(crate) html: &'a Html,
    cascade: &'a Cascade,
    rows: Rows<'a>,
    facts: IdMap<Facts>,
    /// The page's base address; none for a page with no address that names no base whole.
    pub(crate) base: Option<Url>,
    /// The original page addresses of the notes that survive reading.
    footnotes: HashSet<String>,
    /// The addresses of images repeated without alternative text.
    repeated: HashSet<String>,
    /// Where the line goes on after an element that ends its wrappers (touching.rs), by element.
    after_end: IdMap<Option<NodeId>>,
    /// The first child drawn, of a box whose children are drawn in another order than they stand in
    /// (rows.rs `drawn_order`).
    first_drawn: IdMap<NodeRef<'a, Node>>,
    /// The child drawn next after each child of such a box.
    next_drawn: IdMap<Option<NodeRef<'a, Node>>>,
    /// Whether an element is an icon with a name, by element (names.rs).
    icons: IdMap<bool>,
    /// The words elements show on one line, by bound and element (lines.rs).
    lines: HashMap<usize, IdMap<Option<String>>>,
    /// Where the links stretched over cards are written (stretched.rs).
    stretched: Stretched,
    /// The parents whose children a price may run across, once asked (prices.rs).
    price_parents: Option<IdSet>,
    /// The parents whose children's prices were read.
    priced: IdSet,
    /// What each node of a price is written as.
    prices: IdMap<PricePart>,
}

/// Where the reading of an element's children stands.
#[derive(Clone, Copy)]
struct Around {
    inline: bool,
    in_code: bool,
    /// Inside what the caller leaves out: the caller is not asked again.
    within_out: bool,
    /// Inside one line of the page's style.
    in_row: bool,
}

impl<'a> Reading<'a> {
    /// The page read: each element's facts, the caller asked once for each shown element outside
    /// what it leaves out, then the selectors matched.
    pub(crate) fn read(
        page: &'a ParsedPage,
        caller: &mut dyn LeaveOut,
        selectors: &Chosen<'_>,
        stop: &Stop<'_>,
    ) -> Result<Self, Stopped> {
        let html = &page.html;
        let cascade = &page.cascade;
        let base = page.base.clone();
        let mut facts = IdMap::default();
        let mut rows = Rows::default();
        let mut first_drawn = IdMap::default();
        let mut next_drawn = IdMap::default();
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut footnotes = HashSet::new();
        let mut forms = Forms::default();
        let mut states: Vec<(NodeRef<'a, Node>, State, DropDown)> = Vec::new();
        let mut runs: Vec<(Option<bool>, bool)> = Vec::new();
        let mut left = vec![(
            html.tree.root(),
            Around {
                inline: false,
                in_code: false,
                within_out: false,
                in_row: false,
            },
        )];
        while let Some((parent, around)) = left.pop() {
            stop.step()?;
            if let Some(order) = rows::drawn_order(cascade, parent) {
                first_drawn.insert(parent.id(), order[0]);
                for (at, child) in order.iter().enumerate() {
                    next_drawn.insert(child.id(), order.get(at + 1).copied());
                }
            }
            states.clear();
            let mut words_beside = false;
            for child in parent.children() {
                match child.value() {
                    Node::Element(_) => {}
                    Node::Text(text) => {
                        words_beside |= holds_words(&text.text);
                        continue;
                    }
                    _ => continue,
                }
                let drop_down = forms.drop_down(child);
                let state = if !page.shown.contains(&child.id()) {
                    State::Hidden
                } else if around.within_out {
                    State::Shown
                } else {
                    match caller.leave_out(Element::new(child)) {
                        Some(Reason::Notice | Reason::Frame | Reason::DrawnOtherwise) => State::Out,
                        None if selectors.matches(child) => State::Out,
                        None => State::Shown,
                    }
                };
                states.push((child, state, drop_down));
            }
            runs.clear();
            runs.extend(states.iter().map(|&(child, _, drop_down)| {
                let layout = cascade.layout(child.id());
                // A box drawn within its line holds its blocks in it.
                let row_item = !around.in_row
                    && !layout.boxless
                    && layout.flow != Some(Flow::Inline)
                    && (rows.is_row_item(cascade, child)
                        || (layout.inline_box
                            && layout.flow.is_none()
                            && rows::is_one_line(cascade, child)));
                (
                    own_run(child, drop_down, layout, row_item, words_beside),
                    row_item,
                )
            }));
            let inline_beside = states
                .iter()
                .zip(&runs)
                .any(|(&(child, state, ..), &(run, _))| {
                    state != State::Hidden
                        && run == Some(true)
                        && child
                            .value()
                            .as_element()
                            .is_some_and(|element| is_defined_by_html(html_tag(element)))
                });
            for (&(child, state, _), &(run, row_item)) in states.iter().zip(&runs).rev() {
                let Node::Element(element) = child.value() else {
                    continue;
                };
                let tag = html_tag(element);
                // An element HTML does not define, of which its style says nothing, runs in its
                // line only where it stands in one.
                let inline =
                    around.in_row || run.unwrap_or(around.inline || words_beside || inline_beside);
                let layout = cascade.layout(child.id());
                let in_code = around.in_code || matches!(tag, "code" | "pre" | "kbd" | "samp");
                facts.insert(
                    child.id(),
                    Facts {
                        state,
                        inline,
                        in_code,
                        words_hidden: cascade.words_hidden(child.id()),
                        boxed: layout.boxed,
                        flow_set: layout.flow.is_some(),
                    },
                );
                if state == State::Hidden {
                    continue;
                }
                if tag == "img"
                    && !element.attr("alt").is_some_and(holds_words)
                    && let Some(address) = image_written(element, base.as_ref())
                {
                    *counts.entry(address).or_default() += 1;
                }
                let within_out = around.within_out || state == State::Out;
                if !within_out
                    && matches!(element.attr("role"), Some("doc-footnote" | "doc-endnote"))
                    && let Some(id) = element.attr("id").filter(|id| !id.is_empty())
                    && let Some(page) = page.url()
                {
                    let mut note = page.clone();
                    note.set_fragment(Some(id));
                    footnotes.insert(note.into());
                }
                left.push((
                    child,
                    Around {
                        inline,
                        in_code,
                        within_out,
                        in_row: around.in_row || row_item,
                    },
                ));
            }
        }
        let repeated = counts
            .into_iter()
            .filter(|&(_, count)| count >= REPEATED_IMAGE_LEAST)
            .map(|(address, _)| address)
            .collect();
        let mut reading = Self {
            html,
            cascade,
            rows,
            facts,
            base,
            footnotes,
            repeated,
            after_end: IdMap::default(),
            first_drawn,
            next_drawn,
            icons: IdMap::default(),
            lines: HashMap::new(),
            stretched: Stretched::default(),
            price_parents: None,
            priced: IdSet::default(),
            prices: IdMap::default(),
        };
        reading.stretched = reading.stretched_links();
        Ok(reading)
    }

    /// What the reading knows of an element.
    pub(crate) fn facts(&self, node: NodeRef<'_, Node>) -> Option<Facts> {
        self.facts.get(&node.id()).copied()
    }

    /// A reference to a note on the source page. The Markdown has no copy of the DOM IDs, so
    /// its link uses the note's absolute address.
    pub(crate) fn footnote_address(&self, href: &str) -> Option<Url> {
        let href = href.trim();
        if self.footnotes.is_empty() || !href.starts_with('#') {
            return None;
        }
        let address = self.base.as_ref()?.join(href).ok()?;
        self.footnotes.contains(address.as_str()).then_some(address)
    }

    /// Whether an element's style, its `style` attribute cascaded with the page's sheets, draws a
    /// bar of a chart.
    pub(crate) fn draws_bar(&self, element: NodeRef<'_, Node>) -> bool {
        self.cascade
            .painted(element.id())
            .is_some_and(|painted| painted.draws_bar())
    }

    /// Whether an element's style places it: out of its line (absolutely, fixed) or by an offset.
    pub(crate) fn placed(&self, element: NodeRef<'_, Node>) -> bool {
        self.cascade.layout(element.id()).placed
    }

    /// Whether a node is an element the page shows (one it leaves out of the writing among them).
    pub(crate) fn shown(&self, node: NodeRef<'_, Node>) -> bool {
        self.facts(node)
            .is_some_and(|facts| facts.state != State::Hidden)
    }

    /// The elements shown and written, outside every element the page does not show and every one
    /// the caller leaves out.
    pub(crate) fn shown_elements(&self) -> IdSet {
        let mut shown = IdSet::default();
        let mut left = vec![self.html.tree.root()];
        while let Some(node) = left.pop() {
            for child in node.children() {
                if self
                    .facts(child)
                    .is_some_and(|facts| facts.state == State::Shown)
                {
                    shown.insert(child.id());
                    left.push(child);
                }
            }
        }
        shown
    }

    /// Whether a text node's words are drawn.
    pub(crate) fn text_shown(&self, text: NodeRef<'_, Node>) -> bool {
        text.parent()
            .and_then(|parent| self.facts(parent))
            .is_none_or(|facts| !facts.words_hidden)
    }

    /// Whether an image address is repeated without alternative text.
    pub(crate) fn is_repeated(&self, address: &str) -> bool {
        self.repeated.contains(address)
    }

    /// A node's first child in the order the page draws them (rows.rs).
    pub(crate) fn first_drawn_child(&self, node: NodeRef<'a, Node>) -> Option<NodeRef<'a, Node>> {
        match self.first_drawn.get(&node.id()) {
            Some(&first) => Some(first),
            None => node.first_child(),
        }
    }

    /// The sibling drawn after a node, in the order the page draws them (rows.rs).
    pub(crate) fn next_drawn_sibling(&self, node: NodeRef<'a, Node>) -> Option<NodeRef<'a, Node>> {
        match self.next_drawn.get(&node.id()) {
            Some(&next) => next,
            None => node.next_sibling(),
        }
    }

    /// Whether an element in a row its page's style lays out starts a line of its own there
    /// (rows.rs).
    pub(crate) fn starts_line_in_row(&mut self, element: NodeRef<'a, Node>) -> bool {
        let facts = &self.facts;
        let inline =
            |node: NodeRef<'a, Node>| facts.get(&node.id()).is_some_and(|facts| facts.inline);
        self.rows.starts_line(self.cascade, element, inline)
    }
}

/// Whether an element is inline, decided before its position.
fn own_run(
    child: NodeRef<'_, Node>,
    drop_down: DropDown,
    layout: Layout,
    row_item: bool,
    words_beside: bool,
) -> Option<bool> {
    let tag = child.value().as_element().map_or("", html_tag);
    if layout.boxless || row_item {
        return Some(true);
    }
    if let Some(flow) = layout.flow {
        return Some(flow == Flow::Inline);
    }
    if drop_down == DropDown::Drawn || (tag == "select" && follows_its_label(child)) {
        return Some(true);
    }
    if matches!(tag, "input" | "select" | "textarea") {
        return Some(words_beside);
    }
    if default_display(tag) == Display::Block {
        return Some(false);
    }
    is_defined_by_html(tag).then_some(true)
}
