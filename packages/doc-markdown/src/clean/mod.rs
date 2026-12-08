//! Cleaning: the page's shown elements walked once, in the order the page draws them, into the tree
//! Markdown is written from ([`crate::tree`]).

mod cards;
mod code;
mod controls;
mod fields;
mod headings;
mod images;
mod lists;
mod ruby;
mod tables;

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;
use url::Url;

use crate::address::{link_address, written_form};
use crate::caller::{Stop, Stopped};
use crate::read::elements::{html_tag, is_list};
use crate::read::items::{CardLists, card_lists};
use crate::read::names::own_name;
use crate::read::{Facts, IdMap, PricePart, Reading, State};
use crate::read::{math, svg};
use crate::text::without_icons;
use crate::tree::{Id, Kind, NONE, ROOT, Tree};
use controls::BETWEEN_CONTROLS;

/// The page at `address` (none for a page with no address) cleaned; [`Stopped`] when `stop` says
/// so before it is.
pub(crate) fn clean<'a>(
    reading: &mut Reading<'a>,
    address: Option<&Url>,
    stop: &Stop<'_>,
) -> Result<Tree<'a>, Stopped> {
    let tables = tables::Tables::new(reading);
    stop.now()?;
    let viewers = code::CodeViewers::find(reading, address);
    stop.now()?;
    let mut builder = Builder {
        reading,
        tree: Tree::new(),
        current: ROOT,
        open: Vec::new(),
        links: Vec::new(),
        lists: 0,
        made: IdMap::default(),
        tables,
        icons: 0,
        cards: CardLists::default(),
        viewers,
    };
    let cards = card_lists(builder.reading, &|parent| {
        builder.raw_code_alternate(parent).is_some() || builder.viewers.holds(parent)
    });
    stop.now()?;
    builder.cards = cards;
    builder.walk(stop)?;
    let mut tree = builder.tree;
    controls::parted(&mut tree);
    headings::out_of_items(&mut tree);
    headings::outline(&mut tree);
    Ok(tree)
}

/// What an element entered is to the walk when it is left.
enum Role {
    /// A node of the cleaned page, its rules applied when it is left.
    Node,
    /// A list (`ul`, `ol`, `menu`): items inside it are a list's.
    List,
    /// A table (tables/): what it holds put as it is written once it is left.
    Table,
    /// A link, with the first small image without words it held.
    Link { small_image: Option<Option<String>> },
    /// A list item, in a list or not.
    Item { in_list: bool },
}

/// An element entered and not yet left.
struct Open<'a> {
    element: NodeRef<'a, Node>,
    id: Id,
    role: Role,
    /// A space goes after it (touching.rs).
    space_after: bool,
    /// How many texts had icon characters taken out before it was entered.
    icons: usize,
}

struct Builder<'r, 'a> {
    reading: &'r mut Reading<'a>,
    tree: Tree<'a>,
    /// The node what is entered goes in.
    current: Id,
    open: Vec<Open<'a>>,
    /// The places in `open` of the links open.
    links: Vec<usize>,
    /// How many lists are open.
    lists: usize,
    /// The node each element left was cleaned into, where it has one: what tables are made of.
    made: IdMap<Id>,
    tables: tables::Tables<'a>,
    /// How many texts had icon characters taken out so far.
    icons: usize,
    /// The page's card lists, by their parent (cards.rs).
    cards: CardLists,
    /// The code the page draws line by line, and its textareas of code (code/viewers.rs).
    viewers: code::CodeViewers,
}

impl<'a> Builder<'_, 'a> {
    /// The page's nodes in order, each entered, and left after what it holds.
    fn walk(&mut self, stop: &Stop<'_>) -> Result<(), Stopped> {
        let root = self.reading.html.tree.root();
        let mut next = self.reading.first_drawn_child(root);
        while let Some(node) = next {
            stop.step()?;
            next = self.walk_step(root, node);
        }
        self.tree.update_holds(ROOT);
        Ok(())
    }

    /// What a node holds, in order, each entered, and left after what it holds.
    fn walk_within(&mut self, start: NodeRef<'a, Node>) {
        let mut next = self.reading.first_drawn_child(start);
        while let Some(node) = next {
            next = self.walk_step(start, node);
        }
    }

    /// A step of a walk within `start`.
    fn walk_step(
        &mut self,
        start: NodeRef<'a, Node>,
        node: NodeRef<'a, Node>,
    ) -> Option<NodeRef<'a, Node>> {
        if self.enter(node) {
            if let Some(child) = self.reading.first_drawn_child(node) {
                return Some(child);
            }
            self.leave();
        }
        let mut at = node;
        loop {
            if let Some(sibling) = self.reading.next_drawn_sibling(at) {
                return Some(sibling);
            }
            match at.parent() {
                Some(parent) if parent != start => {
                    self.leave();
                    at = parent;
                }
                _ => return None,
            }
        }
    }

    /// Enters a node: whether what it holds is walked.
    fn enter(&mut self, node: NodeRef<'a, Node>) -> bool {
        match node.value() {
            Node::Text(text) => {
                if !self.reading.text_shown(node) {
                    return false;
                }
                // A price across pieces of words is written as one word (read/prices.rs).
                let text: &'a str = match self.reading.price_part(node) {
                    None => &text.text,
                    Some(PricePart::First) => text.text.trim_end(),
                    Some(part) => {
                        self.price_piece(part);
                        return false;
                    }
                };
                // An icon font's characters mean nothing outside the page's font: they are not
                // written.
                match without_icons(text) {
                    None => {
                        self.tree.append(self.current, Kind::Text(text));
                    }
                    Some(words) => {
                        self.icons += 1;
                        if !words.is_empty() {
                            self.tree.append(self.current, Kind::Words(words));
                        }
                    }
                }
                false
            }
            Node::Element(element) => {
                let Some(facts) = self.reading.facts(node) else {
                    return false;
                };
                match facts.state {
                    // An icon's name, clipped away, is written in its place, apart from the words
                    // beside it (names.rs).
                    State::Hidden => {
                        if let Some(name) = self.reading.icon_name(node) {
                            self.space();
                            self.tree.append(self.current, Kind::Words(name));
                            self.space();
                        }
                        false
                    }
                    State::Out => {
                        // On the page, so apart from what it stands between.
                        let (before, after) = self.reading.apart_of(node);
                        if before {
                            self.space();
                        }
                        if after {
                            self.space();
                        }
                        false
                    }
                    State::Shown => {
                        if svg::is_root(element) {
                            if let Some(labels) = svg::labels(node) {
                                let line = self.tree.append(self.current, Kind::Line);
                                self.tree.append(line, Kind::Words(labels));
                                self.tree.update_holds(line);
                            }
                            return false;
                        }
                        if !facts.in_code && self.reading.is_decorative_separator(node) {
                            self.space();
                            return false;
                        }
                        // What repeats a code block beside it is not written (code/viewers.rs).
                        if self.viewers.leaves_out(node) {
                            return false;
                        }
                        // A page's raw code beside a tree of it is written in place of all its
                        // parent shows (code/).
                        if let Some(raw) = self.raw_code_alternate(node) {
                            self.raw_code_block(raw);
                            return false;
                        }
                        // A divider drawn between two things in a line is written as the mark that
                        // parts them (read/dividers.rs).
                        if self.reading.is_drawn_divider(node) {
                            self.tree
                                .append(self.current, Kind::Words(BETWEEN_CONTROLS.to_string()));
                            return false;
                        }
                        match self.reading.price_part(node) {
                            Some(PricePart::First) => {
                                self.enter_element(node, element, facts, true)
                            }
                            Some(part) => {
                                self.price_piece(part);
                                false
                            }
                            None => match self.tables.chart_place(node) {
                                Some(place) => self.chart_part(node, element, facts, place),
                                None => self.enter_element(node, element, facts, false),
                            },
                        }
                    }
                }
            }
            _ => false,
        }
    }

    /// Enters an element; one that starts a price across pieces of words (`price_first`) has no
    /// space after it (read/prices.rs).
    fn enter_element(
        &mut self,
        node: NodeRef<'a, Node>,
        element: &'a Element,
        facts: Facts,
        price_first: bool,
    ) -> bool {
        let tag = html_tag(element);
        // Ruby's annotation slots follow the base directly. Ordinary inline elements can
        // need a space from what they touch (touching.rs).
        let ruby_part = matches!(tag, "rb" | "rt" | "rtc" | "rp");
        let (before, after) = if ruby_part {
            (false, false)
        } else {
            self.reading.apart_of(node)
        };
        let after = after && !price_first;
        if tag.is_empty()
            && let Some(math) = math::read(node, element, self.reading)
        {
            if before {
                self.space();
            }
            let kind = Kind::InlineHtml {
                markup: math.markup,
                text: math.text,
            };
            if math.block {
                let line = self.tree.append(self.current, Kind::Line);
                self.tree.append(line, kind);
                self.tree.update_holds(line);
            } else {
                self.tree.append(self.current, kind);
            }
            if after {
                self.space();
            }
            return false;
        }
        if !ruby_part && facts.inline && self.reading.starts_line_in_row(node) {
            self.tree.append(self.current, Kind::Break);
        } else if before {
            self.space();
        }
        let kind = match tag {
            "img" => {
                self.image(node, element);
                if after {
                    self.space();
                }
                return false;
            }
            "br" => {
                self.tree.append(self.current, Kind::Break);
                return false;
            }
            // A word-break chance writes nothing, but stands between what it parts.
            "wbr" => {
                self.tree.append(self.current, Kind::Span);
                return false;
            }
            "hr" => {
                self.tree.append(self.current, Kind::Rule);
                return false;
            }
            "pre" => {
                self.code_block(node);
                return false;
            }
            // The code a page draws line by line, or a textarea of code.
            _ if self.viewers.writes(node) => {
                self.viewer_block(node);
                return false;
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Kind::Heading(tag.as_bytes()[1] - b'0'),
            "ul" | "ol" => Kind::List {
                ordered: tag == "ol",
                start: lists::start_of(tag, element),
            },
            "li" => Kind::Item,
            "blockquote" => Kind::Quote,
            "a" => match element.attr("href").and_then(|href| {
                written_form(href, self.reading.base.as_ref(), link_address)
                    .or_else(|| self.reading.footnote_address(href).map(String::from))
            }) {
                Some(href) => Kind::Link(href),
                None => Kind::Span,
            },
            // A definition list's term is written in bold on its own line, its details under it.
            "dt" if !facts.inline => Kind::BoldLine,
            "strong" | "b" => Kind::Strong,
            "em" | "i" => Kind::Emphasis,
            "code" => Kind::InlineCode,
            "sup" => Kind::Sup,
            "sub" => Kind::Sub,
            "ruby" | "rb" | "rt" | "rtc" | "rp" => ruby::kind(tag, element),
            _ if facts.inline => Kind::Span,
            _ => Kind::Block,
        };
        let role = match (&kind, tag) {
            (Kind::Link(_), _) => Role::Link { small_image: None },
            (Kind::Item, _) => Role::Item {
                in_list: self.lists > 0,
            },
            _ if tables::is_table(element) => Role::Table,
            _ if is_list(tag) => Role::List,
            _ => Role::Node,
        };
        if matches!(role, Role::List) {
            self.lists += 1;
        }
        if matches!(role, Role::Link { .. }) {
            self.links.push(self.open.len());
        }
        let id = self.tree.append(self.current, kind);
        self.tree.get_mut(id).control = controls::is_own_control(node, element, tag);
        self.tree.get_mut(id).in_line = facts.inline;
        self.open.push(Open {
            element: node,
            id,
            role,
            space_after: after,
            icons: self.icons,
        });
        self.current = id;
        true
    }

    /// Leaves the element entered last, its rules applied.
    fn leave(&mut self) {
        let open = self.open.pop().expect("an element entered");
        self.current = self.tree.get(open.id).parent;
        self.tree.update_holds(open.id);
        let made = tables::Made {
            nodes: &self.made,
            root: open.id,
        };
        let runs = self
            .tables
            .runs_left(self.reading, &mut self.tree, &made, open.element);
        // An element that shows icon characters alone is an icon: it is not written at all.
        let icon = self.icons > open.icons && !self.tree.get(open.id).holds.words;
        let kept = match open.role {
            Role::Node if icon || self.labels_empty_field_alone(open.element, open.id) => {
                self.tree.remove_last_made(open.id);
                false
            }
            Role::Node => {
                let kept = self.close(open.id);
                if kept {
                    if self.reading.is_pagination(open.element) {
                        self.tree.get_mut(open.id).kind = Kind::Line;
                    }
                    self.cards_listed(open.element, open.id);
                    self.stretched_link_on(open.element, open.id);
                }
                kept
            }
            Role::Table => {
                let kept = self.close(open.id);
                let made = tables::Made {
                    nodes: &self.made,
                    root: open.id,
                };
                self.tables
                    .table_left(self.reading, &mut self.tree, &made, open.element);
                kept
            }
            Role::List => {
                self.lists -= 1;
                if runs.is_empty() {
                    self.close(open.id)
                } else {
                    tables::list_parted(&mut self.tree, open.id, &runs);
                    true
                }
            }
            Role::Link { ref small_image } => {
                self.links.pop();
                let element = open.element.value().as_element().expect("an element");
                self.close_link(open.id, open.element, element, small_image.clone())
            }
            Role::Item { in_list } => {
                self.cards_listed(open.element, open.id);
                self.stretched_link_on(open.element, open.id);
                if !in_list {
                    lists::lift_lists_of_lone_item(&mut self.tree, open.id);
                }
                true
            }
        };
        if kept {
            self.made.insert(open.element.id(), open.id);
        }
        if open.space_after {
            self.space();
        }
        if self.tables.is_tick(open.element) {
            self.space();
        }
    }

    fn space(&mut self) {
        self.tree.append(self.current, Kind::Space);
    }

    /// A piece of a price written as its words (read/prices.rs).
    fn price_piece(&mut self, part: PricePart) {
        match part {
            PricePart::FirstWords {
                words,
                space_before,
            } => {
                if space_before {
                    self.space();
                }
                self.tree.append(self.current, Kind::Words(words));
            }
            PricePart::Joined { words, space_after } => {
                self.tree.append(self.current, Kind::Words(words));
                if space_after {
                    self.space();
                }
            }
            PricePart::First | PricePart::Between => {}
        }
    }

    /// The rules of a node left: what it holds is cleaned.
    fn close(&mut self, id: Id) -> bool {
        let holds = self.tree.get(id).holds;
        match self.tree.kind(id) {
            // A heading that shows nothing is no heading; Markdown nests no headings.
            Kind::Heading(_) if !holds.words => {
                self.tree.remove_last_made(id);
                return false;
            }
            Kind::Heading(_) if holds.heading => self.tree.get_mut(id).kind = Kind::Block,
            Kind::Heading(_) if holds.block => headings::heading_and_body(&mut self.tree, id),
            // A term that holds blocks, or shows no words, is a block.
            Kind::BoldLine if holds.block || !holds.words => {
                self.tree.get_mut(id).kind = Kind::Block;
            }
            // Marks around nothing are none: a space where they held one;
            // around blocks, what they hold stands in their place.
            Kind::Strong | Kind::Emphasis | Kind::Sup | Kind::Sub | Kind::InlineCode
                if !holds.words =>
            {
                let held = self.tree.get(id).first != NONE;
                self.tree.remove_last_made(id);
                if held {
                    self.space();
                }
                return false;
            }
            Kind::Strong | Kind::Emphasis | Kind::Sup | Kind::Sub | Kind::InlineCode
                if holds.block =>
            {
                self.tree.get_mut(id).kind = Kind::Span;
            }
            Kind::List { .. } => lists::written(&mut self.tree, id),
            _ => {}
        }
        true
    }

    /// A link left: none when it shows nothing, but for a small image's stand-in.
    fn close_link(
        &mut self,
        id: Id,
        node: NodeRef<'a, Node>,
        element: &Element,
        small_image: Option<Option<String>>,
    ) -> bool {
        let holds = self.tree.get(id).holds;
        if !holds.words {
            // A link stretched over its card that no words of the card take is written with its
            // name (read/stretched.rs).
            let name = own_name(element, "");
            let kind = match (self.reading.stretched_name(node), name, small_image) {
                (Some(stretched), ..) => Kind::Words(stretched.to_string()),
                (None, Some(name), Some(_)) => Kind::Words(name),
                (None, None, Some(Some(src))) => Kind::Image {
                    src,
                    alt: String::new(),
                },
                _ => {
                    self.tree.remove_last_made(id);
                    return false;
                }
            };
            self.tree.remove_descendants_of_last_made(id);
            self.tree.append(id, kind);
            self.tree.update_holds(id);
            return true;
        }
        if holds.heading {
            headings::link_first_heading(&mut self.tree, id);
            self.tree.get_mut(id).kind = Kind::Span;
        } else if holds.block {
            let Kind::Link(href) = std::mem::replace(&mut self.tree.get_mut(id).kind, Kind::Span)
            else {
                unreachable!("a link")
            };
            self.tree.get_mut(id).kind = Kind::LinkLine(href);
        }
        true
    }

    /// An element's words made a link to the address of the link stretched over its card.
    fn stretched_link_on(&mut self, element: NodeRef<'a, Node>, id: Id) {
        let Some(href) = self.reading.stretched_link_on(element) else {
            return;
        };
        let holds = self.tree.get(id).holds;
        if !holds.words {
            return;
        }
        let kind = if holds.block {
            Kind::LinkLine(href.to_string())
        } else {
            Kind::Link(href.to_string())
        };
        let link = self.tree.make(kind);
        let children = self.tree.children(id);
        self.tree.set_children(link, &children);
        self.tree.update_holds(link);
        self.tree.set_children(id, &[link]);
        self.tree.update_holds(id);
    }

    /// An element's children that are cards written as list items (cards.rs).
    fn cards_listed(&mut self, element: NodeRef<'a, Node>, id: Id) {
        if let Some(list) = self.cards.get(&element.id()) {
            cards::listed(&mut self.tree, id, list, &self.made);
        }
    }

    /// The place in `open` of the innermost link open.
    fn innermost_link(&mut self) -> Option<&mut Role> {
        let at = *self.links.last()?;
        Some(&mut self.open[at].role)
    }
}
