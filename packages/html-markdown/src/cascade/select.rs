//! Style rule selectors, parsed and matched like css-select (under its options) on the page as
//! parsed, before any interaction.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fmt;

use cssparser::{CowRcStr, ParseError, Parser as CssParser, ToCss};
use ego_tree::NodeRef;
use scraper::node::Element as Markup;
use scraper::selector::{CssLocalName, CssString, Simple};
use scraper::{CaseSensitivity, Node};
use selectors::OpaqueElement;
use selectors::attr::{AttrSelectorOperation, NamespaceConstraint};
use selectors::bloom::BloomFilter;
use selectors::matching::{ElementSelectorFlags, MatchingContext};
use selectors::parser::{
    Component, ParseRelative, RelativeSelector, Selector, SelectorImpl, SelectorList,
    SelectorParseErrorKind,
};
use selectors::visitor::SelectorVisitor;

use super::sheets::rest_of;
use crate::read::IdSet;

/// A namespace, as the parsed page names one.
type Namespace = <Simple as SelectorImpl>::NamespaceUrl;

const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// The selectors read here: the parsed page's names, these pseudo-classes and pseudo-elements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Impl;

impl SelectorImpl for Impl {
    type ExtraMatchingData<'a> = ();
    type AttrValue = CssString;
    type Identifier = CssLocalName;
    type LocalName = CssLocalName;
    type NamespaceUrl = Namespace;
    type NamespacePrefix = CssLocalName;
    type BorrowedNamespaceUrl = Namespace;
    type BorrowedLocalName = CssLocalName;
    type NonTSPseudoClass = PseudoClass;
    type PseudoElement = PseudoElement;
}

/// A pseudo-class the engine reads as no tree's structure tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PseudoClass {
    /// A state a visitor or the browser gives, which no element of a page as loaded has.
    Visitor,
    Defined,
    Disabled,
    Enabled,
    Checked,
    ReadWrite,
    ReadOnly,
    /// `:any-link`, and `:link`, nothing being visited.
    AnyLink,
    Required,
    Optional,
    /// `:lang()` and the ranges it lists, as written.
    Lang(Box<[Box<str>]>),
    /// One the engine does not read: a selector naming it is left out.
    Unknown,
}

impl PseudoClass {
    fn named(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "hover"
            | "active"
            | "visited"
            | "focus"
            | "focus-visible"
            | "focus-within"
            | "popover-open"
            | "modal"
            | "fullscreen"
            | "-webkit-full-screen"
            | "-moz-full-screen"
            | "-ms-fullscreen" => Self::Visitor,
            "defined" => Self::Defined,
            "disabled" => Self::Disabled,
            "enabled" => Self::Enabled,
            "checked" => Self::Checked,
            "read-write" => Self::ReadWrite,
            "read-only" => Self::ReadOnly,
            "any-link" | "link" => Self::AnyLink,
            "required" => Self::Required,
            "optional" => Self::Optional,
            _ => Self::Unknown,
        }
    }
}

impl ToCss for PseudoClass {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_str(match self {
            Self::Visitor => ":hover",
            Self::Defined => ":defined",
            Self::Disabled => ":disabled",
            Self::Enabled => ":enabled",
            Self::Checked => ":checked",
            Self::ReadWrite => ":read-write",
            Self::ReadOnly => ":read-only",
            Self::AnyLink => ":any-link",
            Self::Required => ":required",
            Self::Optional => ":optional",
            Self::Lang(_) => ":lang()",
            Self::Unknown => ":unknown",
        })
    }
}

impl selectors::parser::NonTSPseudoClass for PseudoClass {
    fn is_active_or_hover(&self) -> bool {
        false
    }

    fn is_user_action_state(&self) -> bool {
        matches!(self, Self::Visitor)
    }
}

/// A pseudo-element: read, so that the list it is in is read, and left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PseudoElement;

impl ToCss for PseudoElement {
    fn to_css<W: fmt::Write>(&self, dest: &mut W) -> fmt::Result {
        dest.write_str("::pseudo")
    }
}

impl selectors::parser::PseudoElement for PseudoElement {
    fn accepts_state_pseudo_classes(&self) -> bool {
        true
    }

    fn valid_after_slotted(&self) -> bool {
        true
    }

    fn valid_after_before_or_after(&self) -> bool {
        true
    }
}

/// Reads the sheets' selectors.
struct Rules;

impl<'i> selectors::parser::Parser<'i> for Rules {
    type Impl = Impl;
    type Error = SelectorParseErrorKind;

    fn parse_is_and_where(&self) -> bool {
        true
    }

    fn parse_has(&self) -> bool {
        true
    }

    fn is_is_alias(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case("matches")
    }

    fn allow_forgiving_selectors(&self) -> bool {
        false
    }

    fn parse_non_ts_pseudo_class(
        &self,
        name: CowRcStr<'i>,
    ) -> Result<PseudoClass, ParseError<SelectorParseErrorKind>> {
        Ok(PseudoClass::named(&name))
    }

    fn parse_non_ts_functional_pseudo_class(
        &self,
        name: CowRcStr<'i>,
        arguments: &mut CssParser<'i>,
        _after_part: bool,
    ) -> Result<PseudoClass, ParseError<SelectorParseErrorKind>> {
        let written = rest_of(arguments);
        if !name.eq_ignore_ascii_case("lang") {
            return Ok(PseudoClass::Unknown);
        }
        Ok(PseudoClass::Lang(
            written
                .split(',')
                .map(|range| unquoted(range.trim()).into())
                .collect(),
        ))
    }

    fn parse_pseudo_element(
        &self,
        _name: CowRcStr<'i>,
    ) -> Result<PseudoElement, ParseError<SelectorParseErrorKind>> {
        Ok(PseudoElement)
    }

    fn parse_functional_pseudo_element(
        &self,
        _name: CowRcStr<'i>,
        arguments: &mut CssParser<'i>,
    ) -> Result<PseudoElement, ParseError<SelectorParseErrorKind>> {
        rest_of(arguments);
        Ok(PseudoElement)
    }
}

/// A range of `:lang()` with the quotes around it taken off.
fn unquoted(range: &str) -> &str {
    let mut chars = range.chars();
    match (chars.next(), chars.next_back()) {
        (Some(open @ ('"' | '\'')), Some(close)) if open == close && range.len() >= 2 => {
            &range[1..range.len() - 1]
        }
        _ => range,
    }
}

/// The selectors of a rule's list (see the module's comment).
pub(super) fn selectors_of(list: &str) -> Vec<Selector<Impl>> {
    let mut input = CssParser::new(list);
    let Ok(list) =
        input.parse_entirely(|input| SelectorList::parse(&Rules, input, ParseRelative::No))
    else {
        return Vec::new();
    };
    list.slice()
        .iter()
        .filter(|selector| selector.visit(&mut Usable))
        .cloned()
        .collect()
}

/// Finds what leaves a selector out: an unknown pseudo-class, a shadow tree's part, a
/// pseudo-element.
struct Usable;

impl SelectorVisitor for Usable {
    type Impl = Impl;

    fn visit_simple_selector(&mut self, component: &Component<Impl>) -> bool {
        !matches!(
            component,
            Component::NonTSPseudoClass(PseudoClass::Unknown)
                | Component::Host(_)
                | Component::Slotted(_)
                | Component::Part(_)
                | Component::Invalid(_)
                | Component::PseudoElement(_)
        )
    }

    fn visit_relative_selector_list(&mut self, list: &[RelativeSelector<Impl>]) -> bool {
        list.iter().all(|relative| relative.selector.visit(self))
    }
}

/// What the page as a whole decides of its elements' states, read once, when first asked.
pub(super) struct PageStates<'a> {
    root: NodeRef<'a, Node>,
    /// The radio buttons checked, the last checked of each group.
    checked_radios: OnceCell<IdSet>,
    /// The first element of each id.
    by_id: OnceCell<HashMap<&'a str, NodeRef<'a, Node>>>,
    /// The page's pragma-set default language.
    pragma_language: OnceCell<Option<&'a str>>,
}

impl<'a> PageStates<'a> {
    pub(super) fn new(root: NodeRef<'a, Node>) -> Self {
        Self {
            root,
            checked_radios: OnceCell::new(),
            by_id: OnceCell::new(),
            pragma_language: OnceCell::new(),
        }
    }

    /// The page's elements in its order, but what a template holds.
    fn elements(&self) -> impl Iterator<Item = (NodeRef<'a, Node>, &'a Markup)> {
        super::elements(self.root)
    }

    /// The form a control belongs to: the one its `form` names by id, else the nearest around it.
    fn form_owner(
        &self,
        control: NodeRef<'a, Node>,
        element: &Markup,
    ) -> Option<NodeRef<'a, Node>> {
        let Some(named) = element.attr("form") else {
            return control.ancestors().find(|up| {
                up.value()
                    .as_element()
                    .is_some_and(|up| is_html(up, &["form"]))
            });
        };
        let by_id = self.by_id.get_or_init(|| {
            let mut by_id = HashMap::new();
            for (node, element) in self.elements() {
                if let Some(id) = element.attr("id") {
                    by_id.entry(id).or_insert(node);
                }
            }
            by_id
        });
        by_id.get(named).copied().filter(|form| {
            form.value()
                .as_element()
                .is_some_and(|form| is_html(form, &["form"]))
        })
    }

    fn checked_radios(&self) -> &IdSet {
        self.checked_radios.get_or_init(|| {
            let mut last_of_group: HashMap<(Option<ego_tree::NodeId>, &str), ego_tree::NodeId> =
                HashMap::new();
            let mut checked = IdSet::default();
            for (node, element) in self.elements() {
                if !is_html(element, &["input"])
                    || input_type(element) != "radio"
                    || element.attr("checked").is_none()
                {
                    continue;
                }
                let name = element.attr("name").unwrap_or("");
                if !name.is_empty() {
                    let owner = self.form_owner(node, element).map(|form| form.id());
                    if let Some(earlier) = last_of_group.insert((owner, name), node.id()) {
                        checked.remove(&earlier);
                    }
                }
                checked.insert(node.id());
            }
            checked
        })
    }

    /// The language the page's last `content-language` pragma sets.
    fn pragma_language(&self) -> Option<&'a str> {
        *self.pragma_language.get_or_init(|| {
            let mut language = None;
            for (_, element) in self.elements() {
                if element.name() != "meta"
                    || !element
                        .attr("http-equiv")
                        .is_some_and(|equiv| equiv.eq_ignore_ascii_case("content-language"))
                {
                    continue;
                }
                let content = element.attr("content").unwrap_or("");
                if content.contains(',') {
                    continue;
                }
                let candidate = content
                    .trim_start()
                    .split(['\t', '\n', '\x0c', '\r', ' '])
                    .next()
                    .unwrap_or("");
                if !candidate.is_empty() {
                    language = Some(candidate);
                }
            }
            language
        })
    }
}

/// Whether an element is an HTML element of one of `names`.
fn is_html(element: &Markup, names: &[&str]) -> bool {
    &*element.name.ns == HTML_NAMESPACE && names.contains(&element.name())
}

/// The type of an input, as HTML reads its `type`: one it does not know, or none, is `text`.
fn input_type(input: &Markup) -> String {
    const TYPES: [&str; 22] = [
        "hidden",
        "text",
        "search",
        "tel",
        "url",
        "email",
        "password",
        "date",
        "month",
        "week",
        "time",
        "datetime-local",
        "number",
        "range",
        "color",
        "checkbox",
        "radio",
        "file",
        "submit",
        "image",
        "reset",
        "button",
    ];
    let written = input.attr("type").unwrap_or("").to_ascii_lowercase();
    if TYPES.contains(&written.as_str()) {
        written
    } else {
        "text".into()
    }
}

/// An element of the page as the selectors match it.
#[derive(Clone, Copy)]
pub(super) struct Styled<'p, 'a> {
    node: NodeRef<'a, Node>,
    element: &'a Markup,
    page: &'p PageStates<'a>,
}

impl fmt::Debug for Styled<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{}>", self.element.name())
    }
}

impl<'p, 'a> Styled<'p, 'a> {
    pub(super) fn new(
        node: NodeRef<'a, Node>,
        element: &'a Markup,
        page: &'p PageStates<'a>,
    ) -> Self {
        Self {
            node,
            element,
            page,
        }
    }

    fn of(&self, node: NodeRef<'a, Node>) -> Option<Self> {
        let element = node.value().as_element()?;
        Some(Self::new(node, element, self.page))
    }

    fn has(&self, attribute: &str) -> bool {
        self.element.attr(attribute).is_some()
    }

    fn parent(&self) -> Option<Self> {
        self.node.parent().and_then(|parent| self.of(parent))
    }

    /// Whether the element is disabled (HTML's `:disabled`).
    fn is_disabled(&self) -> bool {
        let element = self.element;
        if is_html(element, &["optgroup"]) {
            return self.has("disabled");
        }
        if is_html(element, &["option"]) {
            return self.has("disabled")
                || self.parent().is_some_and(|group| {
                    is_html(group.element, &["optgroup"]) && group.has("disabled")
                });
        }
        if !is_html(
            element,
            &["button", "input", "select", "textarea", "fieldset"],
        ) {
            return false;
        }
        self.has("disabled") || self.is_in_disabled_fieldset()
    }

    /// Whether a disabled fieldset holds the element outside its first legend.
    fn is_in_disabled_fieldset(&self) -> bool {
        let mut child = *self;
        while let Some(parent) = child.parent() {
            if is_html(parent.element, &["fieldset"])
                && parent.has("disabled")
                && parent
                    .node
                    .children()
                    .find(|node| {
                        node.value()
                            .as_element()
                            .is_some_and(|element| is_html(element, &["legend"]))
                    })
                    .is_none_or(|legend| legend.id() != child.node.id())
            {
                return true;
            }
            child = parent;
        }
        false
    }

    /// The drop-down or list box an option is in.
    fn select_of(&self) -> Option<Self> {
        let parent = self.parent()?;
        if is_html(parent.element, &["select"]) {
            return Some(parent);
        }
        let grandparent = parent.parent()?;
        (is_html(parent.element, &["optgroup"]) && is_html(grandparent.element, &["select"]))
            .then_some(grandparent)
    }

    /// The options a drop-down or list box has selected.
    fn selected_options(&self) -> Vec<ego_tree::NodeId> {
        let options: Vec<Self> = self
            .node
            .children()
            .filter_map(|child| self.of(child))
            .flat_map(|child| {
                if is_html(child.element, &["option"]) {
                    vec![child]
                } else if is_html(child.element, &["optgroup"]) {
                    child
                        .node
                        .children()
                        .filter_map(|option| self.of(option))
                        .filter(|option| is_html(option.element, &["option"]))
                        .collect()
                } else {
                    Vec::new()
                }
            })
            .collect();
        let marked: Vec<ego_tree::NodeId> = options
            .iter()
            .filter(|option| option.has("selected"))
            .map(|option| option.node.id())
            .collect();
        if self.has("multiple") {
            marked
        } else if let Some(&last) = marked.last() {
            vec![last]
        } else if self.display_size() == 1.0 {
            options
                .iter()
                .find(|option| !option.is_disabled())
                .map(|option| option.node.id())
                .into_iter()
                .collect()
        } else {
            Vec::new()
        }
    }

    /// How many options a drop-down or list box shows at once.
    fn display_size(&self) -> f64 {
        let written = self.element.attr("size").unwrap_or("");
        let digits: &str = {
            let rest = written.trim_start_matches(['\t', '\n', '\x0c', '\r', ' ']);
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            &rest[..end]
        };
        let size = digits.parse::<f64>().unwrap_or(0.0);
        if size > 0.0 {
            size
        } else if self.has("multiple") {
            4.0
        } else {
            1.0
        }
    }

    /// Whether the element is checked (HTML's `:checked`).
    fn is_checked(&self) -> bool {
        if is_html(self.element, &["input"]) {
            return match input_type(self.element).as_str() {
                "checkbox" => self.has("checked"),
                "radio" => self.page.checked_radios().contains(&self.node.id()),
                _ => false,
            };
        }
        if !is_html(self.element, &["option"]) {
            return false;
        }
        match self.select_of() {
            None => self.has("selected"),
            Some(select) => select.selected_options().contains(&self.node.id()),
        }
    }

    /// Whether a visitor can edit the element (HTML's `:read-write`).
    fn is_read_write(&self) -> bool {
        const READ_ONLY_TYPES: [&str; 12] = [
            "text",
            "search",
            "url",
            "tel",
            "email",
            "password",
            "date",
            "month",
            "week",
            "time",
            "datetime-local",
            "number",
        ];
        if is_html(self.element, &["input"]) {
            return READ_ONLY_TYPES.contains(&input_type(self.element).as_str())
                && !self.has("readonly")
                && !self.is_disabled();
        }
        if is_html(self.element, &["textarea"]) {
            return !self.has("readonly") && !self.is_disabled();
        }
        let mut at = Some(*self);
        while let Some(element) = at {
            match element
                .element
                .attr("contenteditable")
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("" | "true" | "plaintext-only") => return true,
                Some("false") => return false,
                _ => {}
            }
            at = element.parent();
        }
        false
    }

    /// Whether `required` applies to an input of the element's type.
    fn is_requirable_input(&self) -> bool {
        let written = self.element.attr("type").unwrap_or("");
        ![
            "hidden", "range", "color", "submit", "image", "reset", "button",
        ]
        .iter()
        .any(|kind| written.eq_ignore_ascii_case(kind))
    }

    /// Whether the element's language is one `ranges` match (`:lang()`).
    fn has_language(&self, ranges: &[Box<str>]) -> bool {
        let mut language = None;
        let mut at = Some(*self);
        while let Some(element) = at {
            if let Some(lang) = element.element.attr("lang") {
                language = Some(lang);
                break;
            }
            at = element.parent();
        }
        let Some(language) = language.or_else(|| self.page.pragma_language()) else {
            return false;
        };
        if language.is_empty() {
            return ranges.iter().any(|range| range.is_empty());
        }
        ranges
            .iter()
            .filter(|range| !range.is_empty())
            .any(|range| extended_filter(language, range))
    }
}

/// Whether a language tag matches a range by RFC 4647's extended filtering.
fn extended_filter(tag: &str, range: &str) -> bool {
    let tag = tag.to_lowercase();
    let range = range.to_lowercase();
    let left: Vec<&str> = tag.split('-').collect();
    let right: Vec<&str> = range.split('-').collect();
    if right[0] != "*" && left[0] != right[0] {
        return false;
    }
    let (mut at_left, mut at_right) = (1, 1);
    while at_right < right.len() {
        if right[at_right] == "*" {
            at_right += 1;
            continue;
        }
        let Some(&subtag) = left.get(at_left).filter(|subtag| !subtag.is_empty()) else {
            return false;
        };
        if subtag == right[at_right] {
            at_left += 1;
            at_right += 1;
            continue;
        }
        if subtag.len() == 1 {
            return false;
        }
        at_left += 1;
    }
    true
}

impl selectors::Element for Styled<'_, '_> {
    type Impl = Impl;

    fn opaque(&self) -> OpaqueElement {
        OpaqueElement::new(self.node.value())
    }

    fn parent_element(&self) -> Option<Self> {
        self.parent()
    }

    fn parent_node_is_shadow_root(&self) -> bool {
        false
    }

    fn containing_shadow_host(&self) -> Option<Self> {
        None
    }

    fn is_pseudo_element(&self) -> bool {
        false
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        self.node
            .prev_siblings()
            .find_map(|sibling| self.of(sibling))
    }

    fn next_sibling_element(&self) -> Option<Self> {
        self.node
            .next_siblings()
            .find_map(|sibling| self.of(sibling))
    }

    fn first_element_child(&self) -> Option<Self> {
        self.node.children().find_map(|child| self.of(child))
    }

    fn is_html_element_in_html_document(&self) -> bool {
        &*self.element.name.ns == HTML_NAMESPACE
    }

    fn has_local_name(&self, name: &CssLocalName) -> bool {
        self.element.name.local == name.0
    }

    fn has_namespace(&self, namespace: &Namespace) -> bool {
        self.element.name.ns == *namespace
    }

    fn is_same_type(&self, other: &Self) -> bool {
        self.element.name == other.element.name
    }

    fn attr_matches(
        &self,
        namespace: &NamespaceConstraint<&Namespace>,
        local_name: &CssLocalName,
        operation: &AttrSelectorOperation<&CssString>,
    ) -> bool {
        self.element.attrs.iter().any(|(key, value)| {
            !matches!(*namespace, NamespaceConstraint::Specific(url) if *url != key.ns)
                && local_name.0 == key.local
                && operation.eval_str(value)
        })
    }

    fn match_non_ts_pseudo_class(
        &self,
        pseudo_class: &PseudoClass,
        _context: &mut MatchingContext<'_, Impl>,
    ) -> bool {
        let name = self.element.name();
        match pseudo_class {
            PseudoClass::Visitor | PseudoClass::Unknown => false,
            PseudoClass::Defined => true,
            PseudoClass::Disabled => self.is_disabled(),
            PseudoClass::Enabled => {
                matches!(
                    name,
                    "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset"
                ) && !self.is_disabled()
            }
            PseudoClass::Checked => self.is_checked(),
            PseudoClass::ReadWrite => self.is_read_write(),
            PseudoClass::ReadOnly => !self.is_read_write(),
            PseudoClass::AnyLink => matches!(name, "a" | "area") && self.has("href"),
            PseudoClass::Required => match name {
                "input" => self.has("required") && self.is_requirable_input(),
                "select" | "textarea" => self.has("required"),
                _ => false,
            },
            PseudoClass::Optional => match name {
                "input" => !self.has("required") && self.is_requirable_input(),
                "select" | "textarea" => !self.has("required"),
                _ => false,
            },
            PseudoClass::Lang(ranges) => self.has_language(ranges),
        }
    }

    fn match_pseudo_element(
        &self,
        _pseudo_element: &PseudoElement,
        _context: &mut MatchingContext<'_, Impl>,
    ) -> bool {
        false
    }

    fn apply_selector_flags(&self, _flags: ElementSelectorFlags) {}

    fn is_link(&self) -> bool {
        matches!(self.element.name(), "a" | "area") && self.has("href")
    }

    fn is_html_slot_element(&self) -> bool {
        false
    }

    fn has_id(&self, id: &CssLocalName, case_sensitivity: CaseSensitivity) -> bool {
        self.element
            .id()
            .is_some_and(|own| case_sensitivity.eq(id.0.as_bytes(), own.as_bytes()))
    }

    fn has_class(&self, name: &CssLocalName, case_sensitivity: CaseSensitivity) -> bool {
        self.element.has_class(&name.0, case_sensitivity)
    }

    fn has_custom_state(&self, _name: &CssLocalName) -> bool {
        false
    }

    fn imported_part(&self, _name: &CssLocalName) -> Option<CssLocalName> {
        None
    }

    fn is_part(&self, _name: &CssLocalName) -> bool {
        false
    }

    /// No element and no text in it but empty text; comments aside.
    fn is_empty(&self) -> bool {
        self.node.children().all(|child| match child.value() {
            Node::Comment(_) => true,
            Node::Text(text) => text.is_empty(),
            _ => false,
        })
    }

    fn is_root(&self) -> bool {
        self.node
            .parent()
            .is_some_and(|parent| parent.value().is_document())
    }

    fn add_element_unique_hashes(&self, _filter: &mut BloomFilter) -> bool {
        false
    }
}
