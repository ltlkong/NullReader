//! The one parser of CSS declaration lists, for `style` attributes and sheet rule blocks
//! (cascade/sheets.rs), per CSS Syntax.

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, Token,
};

/// How a reading keeps a declaration's value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Case {
    /// ASCII lower-cased: its keywords are matched in any case.
    Lower,
    /// In the case it is written in: a value that may name a custom property or a font's family.
    Written,
}

/// One declaration of a property a reading names (`P`).
#[derive(Clone, Debug)]
pub(crate) struct Declaration<P> {
    pub(crate) property: P,
    /// Its value as written: comments taken out, its `!important` taken off, white space trimmed,
    /// and ASCII lower-cased but where it is read as written ([`Case`]).
    pub(crate) text: Box<str>,
    pub(crate) important: bool,
    /// Its value in px, when it is one length in px.
    px: Option<f32>,
}

impl<P> Declaration<P> {
    /// A declaration of `property` with `text` for its value, as important as this one.
    pub(crate) fn longhand<Q>(&self, property: Q, text: &str) -> Declaration<Q> {
        Declaration {
            property,
            text: text.into(),
            important: self.important,
            px: None,
        }
    }
}

/// The declaration of `name` whose value `input` holds, when `named` names it a property read, its
/// value kept as `case` says.
pub(crate) fn declaration_of<'i, P>(
    name: &str,
    input: &mut Parser<'i>,
    named: fn(&str) -> Option<P>,
    case: Case,
) -> Result<Option<Declaration<P>>, ParseError<()>> {
    let start = input.position();
    let mut tokens = 0;
    let mut first = None;
    let mut block = false;
    let mut last_two: [Option<Token<'i>>; 2] = [None, None];
    while let Ok(token) = input.next() {
        block |= matches!(token, Token::CurlyBracketBlock);
        if tokens == 0 {
            first = match token {
                Token::Dimension { value, unit, .. } if unit.eq_ignore_ascii_case("px") => {
                    Some(*value)
                }
                _ => None,
            };
        }
        tokens += 1;
        last_two = [last_two[1].take(), Some(token.clone())];
    }
    if block {
        return Err(ParseError::custom(()));
    }
    let Some(property) = named(name) else {
        return Ok(None);
    };
    let important = matches!(
        &last_two,
        [Some(Token::Delim('!')), Some(Token::Ident(word))] if word.eq_ignore_ascii_case("important")
    );
    let px = if (if important { tokens - 2 } else { tokens }) == 1 {
        first
    } else {
        None
    };
    let mut text = without_comments(input.slice_from(start));
    // Important, the value is what stands before its last `!`.
    if important && let Some(bang) = text.rfind('!') {
        text.truncate(bang);
    }
    let text = text.trim();
    Ok(Some(Declaration {
        property,
        text: match case {
            Case::Lower => text.to_ascii_lowercase().into(),
            Case::Written => text.into(),
        },
        important,
        px,
    }))
}

/// A value's text with its comments taken out.
fn without_comments(written: &str) -> String {
    let mut text = String::with_capacity(written.len());
    let mut rest = written;
    while let Some(at) = rest.find("/*") {
        text.push_str(&rest[..at]);
        rest = rest[at + 2..]
            .find("*/")
            .map_or("", |end| &rest[at + 2 + end + 2..]);
    }
    text.push_str(rest);
    text
}

/// The declarations of the properties `named` names in an element's `style` attribute, in its
/// order, their values kept as `case` says.
pub(crate) fn declarations_of<P>(
    css: &str,
    named: fn(&str) -> Option<P>,
    case: Case,
) -> Vec<Declaration<P>> {
    let mut input = Parser::new(css);
    RuleBodyParser::new(&mut input, &mut AttributeReader { named, case })
        .flatten()
        .flatten()
        .collect()
}

/// A length as a style or an attribute sets it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Side {
    /// Not set.
    Unset,
    /// Set in CSS px.
    Px(f32),
    /// Set in another unit or by a keyword (`50%`, `2em`, `auto`).
    Other,
}

/// What an element's own `style` attribute declares of its size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Declared {
    /// Its `width`.
    pub(crate) width: Side,
    /// Its `height`.
    pub(crate) height: Side,
}

impl Declared {
    /// What a `style` attribute declares.
    pub(crate) fn of(css: &str) -> Self {
        let mut winners: [Option<Declaration<Property>>; Property::COUNT] = Default::default();
        for declaration in declarations_of(css, Property::named, Case::Lower) {
            offer(&mut winners, declaration);
        }
        let side = |property: Property| {
            winners[property as usize]
                .as_ref()
                .map_or(Side::Unset, |declaration| {
                    declaration.px.map_or(Side::Other, Side::Px)
                })
        };
        Self {
            width: side(Property::Width),
            height: side(Property::Height),
        }
    }
}

/// Offers a declaration for its property: it is held when it is important or the one held is not.
fn offer(
    winners: &mut [Option<Declaration<Property>>; Property::COUNT],
    declaration: Declaration<Property>,
) {
    let held = &mut winners[declaration.property as usize];
    if declaration.important || !held.as_ref().is_some_and(|held| held.important) {
        *held = Some(declaration);
    }
}

/// A side an attribute sets: its number in px, unitless or `px`.
pub(crate) fn attribute_side(written: &str) -> Side {
    let mut input = Parser::new(written);
    let px = match input.next() {
        Ok(&Token::Number { value, .. }) => Some(value),
        Ok(Token::Dimension { value, unit, .. }) if unit.eq_ignore_ascii_case("px") => Some(*value),
        _ => None,
    };
    match px {
        Some(value) if input.is_exhausted() => Side::Px(value),
        _ => Side::Other,
    }
}

/// The properties [`Declared`] reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Property {
    Width,
    Height,
}

impl Property {
    const COUNT: usize = 2;

    /// The property a declaration names, in any case; none for one not read.
    fn named(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("width") {
            Some(Self::Width)
        } else if name.eq_ignore_ascii_case("height") {
            Some(Self::Height)
        } else {
            None
        }
    }
}

/// Reads a `style` attribute.
struct AttributeReader<P> {
    named: fn(&str) -> Option<P>,
    case: Case,
}

impl<'i, P> DeclarationParser<'i> for AttributeReader<P> {
    type Declaration = Option<Declaration<P>>;
    type Error = ();

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _start: &ParserState,
    ) -> Result<Option<Declaration<P>>, ParseError<()>> {
        declaration_of(&name, input, self.named, self.case)
    }
}

impl<P> AtRuleParser<'_> for AttributeReader<P> {
    type Prelude = ();
    type AtRule = Option<Declaration<P>>;
    type Error = ();
}

impl<P> QualifiedRuleParser<'_> for AttributeReader<P> {
    type Prelude = ();
    type QualifiedRule = Option<Declaration<P>>;
    type Error = ();
}

impl<P> RuleBodyItemParser<'_, Option<Declaration<P>>, ()> for AttributeReader<P> {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}
