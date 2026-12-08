//! The page's own style, cascaded like a browser's style engine but without layout.

mod boxes;
mod colour;
mod hiding;
mod hints;
mod index;
mod linked;
mod looks;
mod media;
mod paint;
mod properties;
mod select;
mod sheets;
mod variables;
mod words;

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use ego_tree::{NodeId, NodeRef};
use scraper::{Html, Node};
use selectors::context::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, QuirksMode,
    SelectorCaches,
};
use selectors::matching::matches_selector;
use selectors::parser::Selector;
use url::Url;

use crate::caller::{Stop, Stopped};
use crate::read::style::Declaration;
use crate::read::{IdMap, is_shadow_root};
pub(crate) use boxes::{Clear, Flow, PerLine, Side};
pub use colour::Colour;
use index::{Ancestors, Index, PageNames};
pub use linked::{LinkedSheet, linked_sheets};
pub use looks::Look;
use looks::{Looked, Offered};
pub(crate) use paint::{Length, Painted};
use properties::Property;
use select::{Impl, PageStates, Styled};
use sheets::Sheet;
use variables::Variables;

/// What the page's own style says of its elements.
pub(crate) struct Cascade {
    said: IdMap<Said>,
    /// How every element looks, where the looks are read; empty otherwise.
    looks: IdMap<Look>,
}

/// An element's winning value of each property weighed, by [`Property`].
type Values<'v> = [Option<&'v str>; Property::COUNT];

/// What the page's own style says of an element, kept for an element of which it says one at least.
#[derive(Clone, Copy, Default)]
struct Said {
    hidden: bool,
    not_displayed: bool,
    words_hidden: bool,
    clipped_away: bool,
    /// Its font's size, where its own style sets it.
    font: Font,
    /// Its own style raises it above its line.
    raised: bool,
    layout: Layout,
    /// The background it paints, where it paints one.
    painted: Option<Painted>,
}

/// An element's font's size, where its own style sets it.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Font {
    /// Its parent's: its style sets none.
    #[default]
    Inherited,
    /// This many CSS px.
    Px(f32),
    /// Set to a size that cannot be told (`calc()`, `var()`).
    Unknown,
}

/// How the page's own style sets an element's box (boxes.rs).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Layout {
    /// Within its line or a block; none where the style does not say.
    pub(crate) flow: Option<Flow>,
    /// Drawn as a box of its own beside the words around it.
    pub(crate) boxed: bool,
    /// It is drawn as a box within its line (`inline-block`, `inline-flex`).
    pub(crate) inline_box: bool,
    /// It draws no box of its own: what it holds stands in its place.
    pub(crate) boxless: bool,
    /// The side it floats to.
    pub(crate) float: Option<Side>,
    /// The floats before it that it starts below.
    pub(crate) clear: Option<Clear>,
    /// How many of its items it sets side by side in one line; none for an element that stacks its
    /// blocks.
    pub(crate) per_line: Option<PerLine>,
    /// Its items wrap onto further lines where they do not fit one.
    pub(crate) wraps_items: bool,
    /// It is set to fill its line's width: as an item, it stands in a line alone.
    pub(crate) fills_line: bool,
    /// It places itself in its grid, not in its source's order.
    pub(crate) places_itself: bool,
    /// It is set over the whole of the box it is positioned in (`inset: 0`, or 100% wide and high).
    pub(crate) covers: bool,
    /// It is placed: out of its line (absolutely, fixed) or by an offset.
    pub(crate) placed: bool,
}

impl Cascade {
    /// The page's own style cascaded over its elements; [`Stopped`] when `stop` says so before it
    /// is.
    pub(crate) fn of(html: &Html, stop: &Stop<'_>) -> Result<Self, Stopped> {
        Self::read(html, None, stop)
    }

    /// The page's own style cascaded over its elements, and how each looks (looks.rs), the sheets
    /// it links to that `linked` gives read for the looks alone (linked.rs).
    pub(crate) fn with_looks(
        html: &Html,
        linked: &Linked<'_>,
        stop: &Stop<'_>,
    ) -> Result<Self, Stopped> {
        Self::read(html, Some(linked), stop)
    }

    /// The page's own style cascaded over its elements, with how each looks where `linked` is
    /// given (the sheets it links to read with them).
    fn read(html: &Html, linked: Option<&Linked<'_>>, stop: &Stop<'_>) -> Result<Self, Stopped> {
        let looks = linked.is_some();
        let sheets = sheets_in(html.tree.root(), linked);
        stop.now()?;
        let rules = Rules::of(&sheets, &names_in(html.tree.root(), &sheets));
        stop.now()?;
        // Each shadow root's own sheets, for its own tree.
        let shadow_roots: Vec<(NodeId, NodeRef<'_, Node>)> = html
            .tree
            .nodes()
            .filter_map(|node| {
                let content = node
                    .first_child()
                    .filter(|child| matches!(child.value(), Node::Fragment))?;
                node.value()
                    .as_element()
                    .is_some_and(is_shadow_root)
                    .then_some((node.id(), content))
            })
            .collect();
        let shadow_sheets: Vec<(NodeId, NodeRef<'_, Node>, Vec<Sheet>)> = shadow_roots
            .into_iter()
            .map(|(id, content)| (id, content, sheets_in(content, linked)))
            .filter(|(_, _, sheets)| sheets.iter().any(|sheet| !sheet.rules.is_empty()))
            .collect();
        let shadows: Vec<(NodeId, Rules<'_>)> = shadow_sheets
            .iter()
            .map(|(id, content, sheets)| (*id, Rules::of(sheets, &names_in(*content, sheets))))
            .collect();
        // A shadow root's elements' too.
        let attributes = html.tree.nodes().any(|node| {
            node.value()
                .as_element()
                .and_then(|element| element.attr("style"))
                .is_some_and(|style| !style.trim().is_empty())
        });
        // The browser's own sheet, for every tree's elements.
        let agent = looks.then(|| {
            let mut names = PageNames::default();
            for node in html.tree.nodes() {
                if let Some(element) = node.value().as_element() {
                    names.carried_by(element);
                }
            }
            Rules::of(looks::agent_sheets(), &names)
        });
        let (said, looks) = if !looks
            && rules.entries.is_empty()
            && shadows.iter().all(|(_, rules)| rules.entries.is_empty())
            && !attributes
        {
            (IdMap::default(), IdMap::default())
        } else {
            rules.said_of(html, shadows, agent, stop)?
        };
        Ok(Self { said, looks })
    }

    /// How the element looks; none where the looks are not read, or for an element no part of the
    /// page.
    pub(crate) fn look(&self, element: NodeId) -> Option<&Look> {
        self.looks.get(&element)
    }

    /// Whether the page's own style takes the element off the page: itself, or an element around
    /// it.
    pub(crate) fn hides(&self, element: NodeId) -> bool {
        self.said.get(&element).is_some_and(|said| said.hidden)
    }

    /// Whether the element's own `display` is `none`.
    pub(crate) fn not_displayed(&self, element: NodeId) -> bool {
        self.said
            .get(&element)
            .is_some_and(|said| said.not_displayed)
    }

    /// Whether the element's own words are hidden (it is invisible, but for what is visible inside
    /// it).
    pub(crate) fn words_hidden(&self, element: NodeId) -> bool {
        self.said
            .get(&element)
            .is_some_and(|said| said.words_hidden)
    }

    /// Whether the element is taken off the page by its own clipping alone.
    pub(crate) fn clipped_away(&self, element: NodeId) -> bool {
        self.said
            .get(&element)
            .is_some_and(|said| said.clipped_away)
    }

    /// The size of the element's font, CSS px, as its own style or the nearest element around it
    /// that sets one does (`medium` where none does).
    pub(crate) fn font_px(&self, element: NodeRef<'_, Node>) -> Option<f32> {
        for up in std::iter::once(element).chain(element.ancestors()) {
            match self
                .said
                .get(&up.id())
                .map_or(Font::Inherited, |said| said.font)
            {
                Font::Inherited => {}
                Font::Px(px) => return Some(px),
                Font::Unknown => return None,
            }
        }
        Some(words::MEDIUM_FONT_PX)
    }

    /// Whether the element's own style raises it above its line (`vertical-align`).
    pub(crate) fn raised(&self, element: NodeId) -> bool {
        self.said.get(&element).is_some_and(|said| said.raised)
    }

    /// The background the element's own style paints, with the size it sets it to.
    pub(crate) fn painted(&self, element: NodeId) -> Option<Painted> {
        self.said.get(&element).and_then(|said| said.painted)
    }

    /// How the page's own style sets the element's box.
    pub(crate) fn layout(&self, element: NodeId) -> Layout {
        self.said
            .get(&element)
            .map_or_else(Layout::default, |said| said.layout)
    }
}

/// The elements under `root` in the page's order.
fn elements(
    root: NodeRef<'_, Node>,
) -> impl Iterator<Item = (NodeRef<'_, Node>, &scraper::node::Element)> {
    let mut left = vec![root];
    std::iter::from_fn(move || {
        loop {
            let node = left.pop()?;
            let element = node.value().as_element();
            if element.is_none_or(|element| element.name() != "template") {
                let at = left.len();
                left.extend(node.children().filter(|child| child.value().is_element()));
                left[at..].reverse();
            }
            if let Some(element) = element {
                return Some((node, element));
            }
        }
    })
}

/// The style sheets a page links to that its caller gave, and the base their links resolve against,
/// where how the page looks is read.
pub(crate) struct Linked<'a> {
    pub(crate) base: Option<&'a Url>,
    pub(crate) sheets: &'a [LinkedSheet<'a>],
}

/// The sheets of the `<style>` elements of CSS whose media hold under `root`, in their order; where
/// the looks are read (`linked`), with them the sheets its links name that `linked` gives, read
/// for the looks alone.
fn sheets_in(root: NodeRef<'_, Node>, linked: Option<&Linked<'_>>) -> Vec<Sheet> {
    elements(root)
        .filter_map(|(node, element)| {
            if element.name() == "style" {
                let css = media::shown(element.attr("media").unwrap_or(""))
                    && element.attr("type").is_none_or(|kind| {
                        kind.trim().is_empty() || kind.trim().eq_ignore_ascii_case("text/css")
                    });
                return css.then(|| sheets::read(&own_text(node), linked.is_some()));
            }
            let linked = linked.filter(|linked| !linked.sheets.is_empty())?;
            linked::read(element, linked.base, linked.sheets)
        })
        .collect()
}

/// The names the elements under `root` carry.
fn names_in<'a>(root: NodeRef<'a, Node>, sheets: &[Sheet]) -> PageNames<'a> {
    let mut names = PageNames::default();
    if sheets.iter().any(|sheet| !sheet.rules.is_empty()) {
        for (_, element) in elements(root) {
            names.carried_by(element);
        }
    }
    names
}

/// The text a `<style>` holds: its own text.
fn own_text(node: NodeRef<'_, Node>) -> String {
    node.children()
        .filter_map(|child| child.value().as_text())
        .map(|text| &*text.text)
        .collect()
}

/// Where a declaration stands in the cascade, strongest last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    /// A presentational hint of the markup ([`hints`]): the page's, below all its rules.
    Hint,
    SheetNormal,
    AttributeNormal,
    SheetImportant,
    AttributeImportant,
}

/// A layer's rank that stands for no layer: after every layer.
const UNLAYERED: u32 = u32::MAX;

/// A rule as the cascade weighs it.
struct Rule<'s> {
    declarations: &'s [Declaration<Property>],
    looks: &'s [Declaration<Looked>],
    layer: Box<[u32]>,
    order: u32,
}

/// A selector of a rule, kept to be tried.
struct Entry {
    selector: Selector<Impl>,
    rule: u32,
    /// The names it asks of the element's ancestors.
    ancestors: Box<[u64]>,
}

/// The sheets' rules, their selectors kept to be tried.
struct Rules<'s> {
    rules: Vec<Rule<'s>>,
    entries: Vec<Entry>,
    index: Index,
    /// Every name the entries ask of ancestors.
    asked: HashSet<u64>,
}

impl<'s> Rules<'s> {
    /// The rules of `sheets`, less the selectors that ask a name no element of the page carries
    /// (`names`).
    fn of(sheets: &'s [Sheet], names: &PageNames<'_>) -> Self {
        let rank = layer_ranks(sheets);
        let mut rules = Self {
            rules: Vec::new(),
            entries: Vec::new(),
            index: Index::default(),
            asked: HashSet::new(),
        };
        let mut order = 0u32;
        for (sheet_at, sheet) in sheets.iter().enumerate() {
            for rule in &sheet.rules {
                order += 1;
                let at = rules.rules.len() as u32;
                rules.rules.push(Rule {
                    declarations: &rule.declarations,
                    looks: &rule.looks,
                    layer: rank(rule.layer.as_deref(), sheet_at),
                    order,
                });
                for selector in select::selectors_of(&rule.selectors) {
                    if index::asks_missing_name(&selector, names) {
                        continue;
                    }
                    let entry = rules.entries.len() as u32;
                    rules.index.file(&selector, entry);
                    let ancestors = index::ancestor_names(&selector);
                    rules.asked.extend(ancestors.iter().copied());
                    rules.entries.push(Entry {
                        selector,
                        rule: at,
                        ancestors,
                    });
                }
            }
        }
        rules
    }

    /// What the rules and the `style` attributes say of the page's elements.
    fn said_of(
        mut self,
        html: &Html,
        mut shadows: Vec<(NodeId, Rules<'s>)>,
        mut agent: Option<Rules<'s>>,
        stop: &Stop<'_>,
    ) -> Result<(IdMap<Said>, IdMap<Look>), Stopped> {
        /// An element with what it takes from the elements around it.
        struct Visit {
            node: NodeId,
            parent: Option<usize>,
            gone: bool,
            not_displayed: bool,
            /// Gone by its own clipping alone.
            clipped_away: bool,
            /// Its font's size, CSS px; none where it cannot be told.
            font_px: Option<f32>,
            /// Its own style sets its font's size.
            font_set: bool,
            raised: bool,
            content_gone: bool,
            invisible: bool,
            visible_inside: bool,
            /// It makes its children boxes of their own.
            boxes_items: bool,
            layout: Layout,
            painted: Option<Painted>,
        }
        let page = PageStates::new(html.tree.root());
        let mut caches = SelectorCaches::default();
        let mut context = MatchingContext::new(
            MatchingMode::Normal,
            None,
            &mut caches,
            QuirksMode::NoQuirks,
            NeedsSelectorFlags::No,
            MatchingForInvalidation::No,
        );
        // One filter for every tree's rules.
        let mut asked = std::mem::take(&mut self.asked);
        for rules in shadows
            .iter_mut()
            .map(|(_, rules)| rules)
            .chain(agent.as_mut())
        {
            asked.extend(std::mem::take(&mut rules.asked));
        }
        let mut ancestors = Ancestors::new(asked);
        // Each tree's index, apart from its rules.
        let mut page_index = std::mem::take(&mut self.index);
        let mut shadow_indexes: Vec<Index> = shadows
            .iter_mut()
            .map(|(_, rules)| std::mem::take(&mut rules.index))
            .collect();
        let mut agent_index = agent.as_mut().map(|rules| std::mem::take(&mut rules.index));
        let (page_rules, shadows, agent) = (&self, &shadows, agent.as_ref());
        // Each element's presentational hints, read as declarations of each kind.
        let link = html
            .tree
            .nodes()
            .filter_map(|node| node.value().as_element())
            .find(|element| element.name() == "body")
            .and_then(|body| body.attr("link"));
        let hinted: IdMap<Hinted> = html
            .tree
            .nodes()
            .filter_map(|node| {
                let css = hints::of(node.value().as_element()?, link)?;
                let looked = if agent.is_some() {
                    looks::of_attribute(&css)
                } else {
                    Vec::new()
                };
                let said = properties::of_attribute(&css);
                Some((node.id(), Hinted { said, looked }))
            })
            .collect();
        // The looks' declarations of each `style` attribute, as written.
        let attribute_looks: IdMap<Vec<Declaration<Looked>>> = if agent.is_some() {
            html.tree
                .nodes()
                .filter_map(|node| {
                    let style = node.value().as_element()?.attr("style")?;
                    let declared = looks::of_attribute(style);
                    (!declared.is_empty()).then_some((node.id(), declared))
                })
                .collect()
        } else {
            IdMap::default()
        };
        let mut variables = Variables::default();
        let mut visits: Vec<Visit> = Vec::new();
        // Each visit's look and the scope of the custom properties it sees, where the looks are
        // read.
        let mut looks_of: Vec<Look> = Vec::new();
        let mut scopes_of: Vec<Option<usize>> = Vec::new();
        let mut path: Vec<usize> = Vec::new();
        let mut candidates = Vec::new();
        // The root's font size, for `rem`: `medium` for the root's own.
        let mut root_px = Some(words::MEDIUM_FONT_PX);
        let mut look_root_px = Some(words::MEDIUM_FONT_PX);
        // Each element, its depth, and the tree whose rules it takes.
        let mut left: Vec<(NodeRef<'_, Node>, usize, Tree)> = Vec::new();
        push_children(&mut left, html.tree.root(), 0, Tree::Page);
        while let Some((node, depth, tree)) = left.pop() {
            stop.step()?;
            let Node::Element(element) = node.value() else {
                continue;
            };
            while path.len() > depth {
                path.pop();
                ancestors.leave();
            }
            // A shadow root's content stands where its template does.
            if is_shadow_root(element) {
                if let Some(content) = node
                    .first_child()
                    .filter(|child| matches!(child.value(), Node::Fragment))
                {
                    let own = shadows.iter().position(|(root, _)| *root == node.id());
                    push_children(&mut left, content, depth, Tree::Shadow(own));
                }
                continue;
            }
            let parent = path.last().copied();
            let attribute = element
                .attr("style")
                .filter(|style| !style.trim().is_empty())
                .map_or_default(properties::of_attribute);
            let mut winners: [Option<Weighed<'_>>; Property::COUNT] = Default::default();
            let mut offered = Offered::default();
            let hints = hinted.get(&node.id());
            for (at, declaration) in hints.map_or(&[][..], |h| &h.said).iter().enumerate() {
                offer(&mut winners, declaration, Weighed::in_hint(declaration, at));
            }
            for (at, declaration) in hints.map_or(&[][..], |h| &h.looked).iter().enumerate() {
                offered.offer(&declaration.property, Weighed::in_hint(declaration, at));
            }
            let styled = Styled::new(node, element, &page);
            let rules = match tree {
                Tree::Page => Some((&mut page_index, page_rules)),
                Tree::Shadow(Some(at)) => Some((&mut shadow_indexes[at], &shadows[at].1)),
                Tree::Shadow(None) => None,
            };
            if let Some((index, rules)) = rules {
                index.candidates(element, &mut candidates);
                for &at in &candidates {
                    let entry = &rules.entries[at as usize];
                    if !ancestors.carry_all(&entry.ancestors)
                        || !matches_selector(&entry.selector, 0, None, &styled, &mut context)
                    {
                        continue;
                    }
                    let rule = &rules.rules[entry.rule as usize];
                    let specificity = entry.selector.specificity();
                    for (at, declaration) in rule.declarations.iter().enumerate() {
                        offer(
                            &mut winners,
                            declaration,
                            Weighed::in_sheet(declaration, rule, specificity, at),
                        );
                    }
                    for (at, declaration) in rule.looks.iter().enumerate() {
                        offered.offer(
                            &declaration.property,
                            Weighed::in_sheet(declaration, rule, specificity, at),
                        );
                    }
                }
            }
            for (at, declaration) in attribute.iter().enumerate() {
                offer(
                    &mut winners,
                    declaration,
                    Weighed::in_attribute(declaration, at),
                );
            }
            if let (Some(index), Some(agent)) = (agent_index.as_mut(), agent) {
                index.candidates(element, &mut candidates);
                for &at in &candidates {
                    let entry = &agent.entries[at as usize];
                    if !ancestors.carry_all(&entry.ancestors)
                        || !matches_selector(&entry.selector, 0, None, &styled, &mut context)
                    {
                        continue;
                    }
                    let rule = &agent.rules[entry.rule as usize];
                    let specificity = entry.selector.specificity();
                    for (at, declaration) in rule.looks.iter().enumerate() {
                        offered.offer_agent(
                            &declaration.property,
                            Weighed::in_sheet(declaration, rule, specificity, at),
                        );
                    }
                }
                for (at, declaration) in attribute_looks
                    .get(&node.id())
                    .map_or(&[][..], Vec::as_slice)
                    .iter()
                    .enumerate()
                {
                    offered.offer(
                        &declaration.property,
                        Weighed::in_attribute(declaration, at),
                    );
                }
                let parent_scope = parent.and_then(|at| scopes_of[at]);
                let scope = if offered.declares_custom() {
                    Some(variables.scope(parent_scope, offered.custom()))
                } else {
                    parent_scope
                };
                let look = looks::computed(
                    &offered,
                    parent.map(|at| &looks_of[at]),
                    look_root_px,
                    &mut variables,
                    scope,
                );
                if parent.is_none() {
                    look_root_px = look.font_size_px();
                }
                looks_of.push(look);
                scopes_of.push(scope);
            }
            let values: Values<'_> = winners.map(|winner| winner.map(|winner| winner.value));
            let own = hiding::own(&values, element.name());
            let (parent_gone, parent_invisible, parent_boxes_items) =
                parent.map_or((false, false, false), |at| {
                    let parent = &visits[at];
                    (
                        parent.gone || parent.content_gone,
                        parent.invisible,
                        parent.boxes_items,
                    )
                });
            let own_box = boxes::own(&values);
            let own_words = words::own(&values);
            let parent_px = parent.map_or(Some(words::MEDIUM_FONT_PX), |at| visits[at].font_px);
            let font_px = words::font_px_of(own_words.font_size, parent_px, root_px);
            if parent.is_none() {
                root_px = font_px;
            }
            let gone_around = own.gone || parent_gone;
            visits.push(Visit {
                node: node.id(),
                parent,
                gone: gone_around || own.clipped,
                not_displayed: own.not_displayed,
                clipped_away: own.clipped && !gone_around,
                font_px,
                font_set: own_words.font_size.is_some(),
                raised: own_words.raised,
                content_gone: own.content_gone,
                invisible: own.hidden.unwrap_or(parent_invisible),
                visible_inside: false,
                // An element with no box of its own passes its parent's boxing on: its children are
                // that box's items.
                boxes_items: if own_box.boxless {
                    parent_boxes_items
                } else {
                    own_box.boxes_items
                },
                layout: Layout {
                    flow: own_box.flow,
                    // A float is a box of its own too: its words never run into theirs.
                    boxed: own_box.inline_box || own_box.float.is_some() || parent_boxes_items,
                    inline_box: own_box.inline_box,
                    boxless: own_box.boxless,
                    float: own_box.float,
                    clear: own_box.clear,
                    per_line: own_box.per_line,
                    wraps_items: own_box.wraps_items,
                    fills_line: own_box.fills_line,
                    places_itself: own_box.places_itself,
                    covers: own_box.covers,
                    placed: own_box.placed,
                },
                painted: paint::own(&values),
            });
            ancestors.enter(element);
            path.push(visits.len() - 1);
            if element.name() != "template" {
                push_children(&mut left, node, depth + 1, tree);
            }
        }
        // Last to first: every element is seen after all inside it.
        for at in (0..visits.len()).rev() {
            let visit = &visits[at];
            if let Some(parent) = visit.parent
                && !visit.gone
                && (!visit.invisible || visit.visible_inside)
            {
                visits[parent].visible_inside = true;
            }
        }
        let looks: IdMap<Look> = visits
            .iter()
            .map(|visit| visit.node)
            .zip(looks_of)
            .collect();
        let said: IdMap<Said> = visits
            .into_iter()
            .filter_map(|visit| {
                let said = Said {
                    hidden: visit.gone || (visit.invisible && !visit.visible_inside),
                    not_displayed: visit.not_displayed,
                    words_hidden: visit.invisible,
                    clipped_away: visit.clipped_away && !visit.invisible,
                    font: match (visit.font_set, visit.font_px) {
                        (false, _) => Font::Inherited,
                        (true, Some(px)) => Font::Px(px),
                        (true, None) => Font::Unknown,
                    },
                    raised: visit.raised,
                    layout: visit.layout,
                    painted: visit.painted,
                };
                (said.hidden
                    || said.not_displayed
                    || said.words_hidden
                    || said.font != Font::Inherited
                    || said.raised
                    || said.layout != Layout::default()
                    || said.painted.is_some())
                .then_some((visit.node, said))
            })
            .collect();
        Ok((said, looks))
    }
}

/// The tree of the page an element is in, whose rules it takes.
#[derive(Clone, Copy)]
enum Tree {
    Page,
    Shadow(Option<usize>),
}

/// Puts the element children of `node` on `left`, the first last, so that it is taken first.
fn push_children<'a>(
    left: &mut Vec<(NodeRef<'a, Node>, usize, Tree)>,
    node: NodeRef<'a, Node>,
    depth: usize,
    tree: Tree,
) {
    let at = left.len();
    left.extend(
        node.children()
            .filter(|child| child.value().is_element())
            .map(|child| (child, depth, tree)),
    );
    left[at..].reverse();
}

/// An element's presentational hints ([`hints`]) as declarations of each kind the cascade weighs.
struct Hinted {
    said: Vec<Declaration<Property>>,
    /// Empty where the looks are not read.
    looked: Vec<Declaration<Looked>>,
}

/// A declaration where the cascade weighs it.
#[derive(Clone, Copy)]
struct Weighed<'v> {
    value: &'v str,
    tier: Tier,
    layer: &'v [u32],
    specificity: u32,
    order: (u32, u32),
}

impl<'v> Weighed<'v> {
    /// A declaration of a sheet's rule, the `at`th in it, by a selector of `specificity`.
    fn in_sheet<P>(
        declaration: &'v Declaration<P>,
        rule: &'v Rule<'_>,
        specificity: u32,
        at: usize,
    ) -> Self {
        Self {
            value: &declaration.text,
            tier: if declaration.important {
                Tier::SheetImportant
            } else {
                Tier::SheetNormal
            },
            layer: &rule.layer,
            specificity,
            order: (rule.order, at as u32),
        }
    }

    /// A presentational hint's declaration, the `at`th its element's hints make.
    fn in_hint<P>(declaration: &'v Declaration<P>, at: usize) -> Self {
        Self {
            value: &declaration.text,
            tier: Tier::Hint,
            layer: &[],
            specificity: 0,
            order: (0, at as u32),
        }
    }

    /// A declaration of a `style` attribute, the `at`th in it.
    fn in_attribute<P>(declaration: &'v Declaration<P>, at: usize) -> Self {
        Self {
            value: &declaration.text,
            tier: if declaration.important {
                Tier::AttributeImportant
            } else {
                Tier::AttributeNormal
            },
            layer: &[],
            specificity: 0,
            order: (0, at as u32),
        }
    }

    /// Whether the declaration wins over `holder`, of one property.
    fn wins(&self, holder: &Self) -> bool {
        if self.tier != holder.tier {
            return self.tier > holder.tier;
        }
        match compare_ranks(self.layer, holder.layer) {
            Ordering::Equal => {}
            layers => {
                return if self.tier == Tier::SheetImportant {
                    layers == Ordering::Less
                } else {
                    layers == Ordering::Greater
                };
            }
        }
        if self.specificity != holder.specificity {
            return self.specificity > holder.specificity;
        }
        self.order > holder.order
    }
}

/// Offers a declaration for its property: it is held when it wins over the one held.
fn offer<'v>(
    winners: &mut [Option<Weighed<'v>>; Property::COUNT],
    declaration: &Declaration<Property>,
    weighed: Weighed<'v>,
) {
    let held = &mut winners[declaration.property as usize];
    if held.as_ref().is_none_or(|holder| weighed.wins(holder)) {
        *held = Some(weighed);
    }
}

/// Compares two layers' ranks element by element; a missing element counts as before any.
fn compare_ranks(one: &[u32], other: &[u32]) -> Ordering {
    for at in 0..one.len().max(other.len()) {
        let mine = one.get(at).map_or(-1, |&rank| i64::from(rank));
        let theirs = other.get(at).map_or(-1, |&rank| i64::from(rank));
        if mine != theirs {
            return mine.cmp(&theirs);
        }
    }
    Ordering::Equal
}

/// A layer's dotted name as it stands among all the page's sheets.
fn layer_among_sheets(layer: &str, sheet_at: usize) -> String {
    layer
        .split('.')
        .map(|part| {
            if sheets::is_anonymous_layer(part) {
                format!("{part}@{sheet_at}")
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// Where each layer stands, as a browser orders them.
fn layer_ranks(sheets: &[Sheet]) -> impl Fn(Option<&str>, usize) -> Box<[u32]> {
    fn register(
        path: &str,
        positions: &mut HashMap<String, u32>,
        counts: &mut HashMap<String, u32>,
    ) {
        if positions.contains_key(path) {
            return;
        }
        let parent = path.rfind('.').map_or("", |at| &path[..at]);
        if !parent.is_empty() {
            register(parent, positions, counts);
        }
        let count = counts.entry(parent.to_string()).or_default();
        positions.insert(path.to_string(), *count);
        *count += 1;
    }
    let mut positions = HashMap::new();
    let mut counts = HashMap::new();
    // The page's own sheets' layers first: a sheet it links to, read for the looks alone, moves no
    // layer of theirs, so what they say of the page is what it is without it.
    let own_first = sheets
        .iter()
        .enumerate()
        .filter(|(_, sheet)| !sheet.linked)
        .chain(sheets.iter().enumerate().filter(|(_, sheet)| sheet.linked));
    for (sheet_at, sheet) in own_first {
        for layer in sheet
            .layers
            .iter()
            .chain(sheet.rules.iter().filter_map(|rule| rule.layer.as_ref()))
        {
            register(
                &layer_among_sheets(layer, sheet_at),
                &mut positions,
                &mut counts,
            );
        }
    }
    move |layer, sheet_at| {
        let Some(layer) = layer else {
            return Box::new([UNLAYERED]);
        };
        let path = layer_among_sheets(layer, sheet_at);
        let mut rank: Vec<u32> = path
            .match_indices('.')
            .map(|(at, _)| &path[..at])
            .chain(std::iter::once(path.as_str()))
            .map(|prefix| positions.get(prefix).copied().unwrap_or(0))
            .collect();
        rank.push(UNLAYERED);
        rank.into_boxed_slice()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/cascade/mod.rs"]
mod tests;
