//! A style sheet read only for what decides visibility.

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
};

use super::looks::Looked;
use super::media;
use super::properties::{self, Named, Property};
use crate::read::style::{self, Case, Declaration};

/// A style rule: its selector list as a browser reads it, the cascade layer it is in and its
/// declarations of the properties read, in their order, and of the looks'.
#[derive(Debug)]
pub(super) struct Rule {
    pub(super) selectors: String,
    pub(super) layer: Option<String>,
    pub(super) declarations: Vec<Declaration<Property>>,
    pub(super) looks: Vec<Declaration<Looked>>,
}

/// A sheet's rules that declare a property read, in its order, and the layers it names, first named
/// first.
#[derive(Default, Debug)]
pub(super) struct Sheet {
    pub(super) rules: Vec<Rule>,
    pub(super) layers: Vec<String>,
    /// A sheet the page links to, read for its looks alone ([`super::linked::read`]).
    pub(super) linked: bool,
}

/// Whether a layer's name is an anonymous layer's (`@layer { }`).
pub(super) fn is_anonymous_layer(name: &str) -> bool {
    name.starts_with('#')
}

/// A sheet's text read into its rules (see the module's comment), the looks' declarations too where
/// `looks` says so.
pub(super) fn read(text: &str, looks: bool) -> Sheet {
    let mut sheet = SheetState {
        looks,
        ..SheetState::default()
    };
    let mut rules = Vec::new();
    let mut input = Parser::new(text);
    let mut reader = Reader {
        sheet: &mut sheet,
        rules: &mut rules,
        layer: None,
        outer: None,
        declarations: Vec::new(),
        looks: Vec::new(),
    };
    for _ in StyleSheetParser::new(&mut input, &mut reader) {}
    Sheet {
        rules,
        layers: sheet.layers,
        linked: false,
    }
}

/// What a sheet being read keeps across its blocks.
#[derive(Default)]
struct SheetState {
    layers: Vec<String>,
    anonymous_layers: usize,
    looks: bool,
}

impl SheetState {
    /// Names a layer in the sheet's order of layers where it is first named.
    fn name(&mut self, layer: &str) {
        if !self.layers.iter().any(|named| named == layer) {
            self.layers.push(layer.to_string());
        }
    }
}

/// Reads one block of a sheet.
struct Reader<'r> {
    sheet: &'r mut SheetState,
    rules: &'r mut Vec<Rule>,
    /// The layer the block is in.
    layer: Option<String>,
    /// The selector list of the rule the block is in, resolved.
    outer: Option<String>,
    declarations: Vec<Declaration<Property>>,
    looks: Vec<Declaration<Looked>>,
}

impl Reader<'_> {
    /// Reads a block in `layer`, under `outer`.
    fn read_block(&mut self, input: &mut Parser<'_>, layer: Option<String>, outer: Option<String>) {
        let mut nested = Vec::new();
        let mut reader = Reader {
            sheet: &mut *self.sheet,
            rules: &mut nested,
            layer: layer.clone(),
            outer: outer.clone(),
            declarations: Vec::new(),
            looks: Vec::new(),
        };
        for _ in RuleBodyParser::new(input, &mut reader) {}
        let Reader {
            declarations,
            looks,
            ..
        } = reader;
        if let Some(selectors) = outer
            && (!declarations.is_empty() || !looks.is_empty())
        {
            self.rules.push(Rule {
                selectors,
                layer,
                declarations,
                looks,
            });
        }
        self.rules.append(&mut nested);
    }
}

/// An at-rule's prelude, as far as the reading tells at-rules apart.
enum AtRule {
    /// `@media`, whether its queries hold.
    Media(bool),
    /// `@supports`, whose condition is taken to hold.
    Supports,
    /// `@layer` and the names it lists.
    Layer(Vec<String>),
}

/// The text of what is left of `input`, its tokens consumed.
pub(super) fn rest_of<'i>(input: &mut Parser<'i>) -> &'i str {
    let start = input.position();
    while input.next().is_ok() {}
    input.slice_from(start)
}

/// The dotted name of a layer named `name` in `layer`.
fn layer_in(layer: Option<&str>, name: &str) -> String {
    match layer {
        Some(layer) => format!("{layer}.{name}"),
        None => name.to_string(),
    }
}

impl<'i> QualifiedRuleParser<'i> for Reader<'_> {
    type Prelude = String;
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<String, ParseError<()>> {
        Ok(rest_of(input).trim().to_string())
    }

    fn parse_block(
        &mut self,
        prelude: String,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), ParseError<()>> {
        let selectors = nested(&prelude, self.outer.as_deref());
        self.read_block(input, self.layer.clone(), Some(selectors));
        Ok(())
    }
}

impl<'i> AtRuleParser<'i> for Reader<'_> {
    type Prelude = AtRule;
    type AtRule = ();
    type Error = ();

    fn parse_prelude(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<AtRule, ParseError<()>> {
        if name.eq_ignore_ascii_case("media") {
            Ok(AtRule::Media(media::shown(rest_of(input))))
        } else if name.eq_ignore_ascii_case("supports") {
            rest_of(input);
            Ok(AtRule::Supports)
        } else if name.eq_ignore_ascii_case("layer") {
            let names = rest_of(input)
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect();
            Ok(AtRule::Layer(names))
        } else {
            Err(ParseError::custom(()))
        }
    }

    fn rule_without_block(&mut self, prelude: AtRule, _start: &ParserState) -> Result<(), ()> {
        if let AtRule::Layer(names) = prelude {
            for name in names {
                self.sheet.name(&layer_in(self.layer.as_deref(), &name));
            }
        }
        Ok(())
    }

    fn parse_block(
        &mut self,
        prelude: AtRule,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), ParseError<()>> {
        let mut layer = self.layer.clone();
        match prelude {
            AtRule::Media(false) => return Ok(()),
            AtRule::Media(true) | AtRule::Supports => {}
            AtRule::Layer(names) => {
                for name in &names {
                    self.sheet.name(&layer_in(self.layer.as_deref(), name));
                }
                match names.as_slice() {
                    [] => {
                        let name = format!("#{}", self.sheet.anonymous_layers);
                        self.sheet.anonymous_layers += 1;
                        let anonymous = layer_in(self.layer.as_deref(), &name);
                        self.sheet.name(&anonymous);
                        layer = Some(anonymous);
                    }
                    [name] => layer = Some(layer_in(self.layer.as_deref(), name)),
                    _ => {}
                }
            }
        }
        self.read_block(input, layer, self.outer.clone());
        Ok(())
    }
}

impl<'i> DeclarationParser<'i> for Reader<'_> {
    type Declaration = ();
    type Error = ();

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _start: &ParserState,
    ) -> Result<(), ParseError<()>> {
        let value = input.state();
        if let Some(declaration) = style::declaration_of(&name, input, Named::of, Case::Lower)? {
            properties::weighed(declaration, &mut self.declarations);
        }
        if self.sheet.looks {
            // The same value read again, as written.
            input.reset(&value);
            if let Some(declaration) =
                style::declaration_of(&name, input, Looked::of, Case::Written)?
            {
                self.looks.push(declaration);
            }
        }
        Ok(())
    }
}

impl RuleBodyItemParser<'_, (), ()> for Reader<'_> {
    fn parse_declarations(&self) -> bool {
        self.outer.is_some()
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

/// The number a numeric token's text starts with (`+1.5e2` of `+1.5e2px`), read in full precision.
pub(super) fn number_of(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    end += digits(end);
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end += 1 + digits(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        if bytes.get(end + 1 + sign).is_some_and(u8::is_ascii_digit) {
            end += 1 + sign + digits(end + 1 + sign);
        }
    }
    text[..end].parse().unwrap_or(f64::NAN)
}

/// The selector list of a rule nested in one whose list is `outer` (CSS Nesting), each of its
/// selectors nested on its own.
pub(super) fn nested(list: &str, outer: Option<&str>) -> String {
    let Some(outer) = outer else {
        return list.to_string();
    };
    let parent = format!(":is({outer})");
    split_list(list)
        .into_iter()
        .map(|selector| {
            if outside_strings(selector).any(|(_, c)| c == '&') {
                let mut written = String::with_capacity(selector.len() + parent.len());
                let mut from = 0;
                for (at, _) in outside_strings(selector).filter(|&(_, c)| c == '&') {
                    written.push_str(&selector[from..at]);
                    written.push_str(&parent);
                    from = at + 1;
                }
                written.push_str(&selector[from..]);
                written
            } else {
                format!("{parent} {selector}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A selector list's selectors, split at its commas outside brackets and quoted strings, each
/// trimmed.
fn split_list(list: &str) -> Vec<&str> {
    let mut selectors = Vec::new();
    let mut depth = 0usize;
    let mut from = 0;
    for (at, c) in outside_strings(list) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                selectors.push(list[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    selectors.push(list[from..].trim());
    selectors
}

/// The characters of a selector outside its quoted strings and escapes, with where each stands.
fn outside_strings(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut chars = text.char_indices();
    let mut quote: Option<char> = None;
    std::iter::from_fn(move || {
        loop {
            let (at, c) = chars.next()?;
            match (quote, c) {
                (_, '\\') => {
                    chars.next();
                }
                (Some(open), c) if c == open => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, c) => return Some((at, c)),
            }
        }
    })
}
