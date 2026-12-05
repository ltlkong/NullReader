//! Whether a media query list holds for the one browser a page is read as.

use cssparser::{ParseError, Parser, Token as CssToken};

use super::sheets::number_of;

/// A token of a media query list, nested blocks flattened.
#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// An identifier, lowercased.
    Ident(String),
    Number(f64),
    /// A number and its unit, lowercased.
    Dimension(f64, String),
    /// Two numbers above 0 with a `/` between: made by a feature's reading.
    Ratio(f64, f64),
    Delim(char),
    Colon,
    Comma,
    /// `(`.
    Open,
    /// `)`, whatever it closes.
    Close,
    /// A function's name and its `(`.
    Function,
    OpenSquare,
    CloseSquare,
    /// Anything else (a string, a hash, a percentage, an address).
    Other,
}

/// A token and whether white space stands before it.
#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    space_before: bool,
}

/// Whether a media query list holds (see the module's comment).
pub(super) fn shown(list: &str) -> bool {
    if list.trim().is_empty() {
        return true;
    }
    let mut tokens = Vec::new();
    let mut input = Parser::new(list);
    if flatten(&mut input, &mut tokens).is_err() {
        return false;
    }
    let queries = split(&tokens);
    if let [only] = queries.as_slice()
        && only.is_empty()
    {
        return true;
    }
    queries
        .into_iter()
        .any(|tokens| query(tokens).is_some_and(Query::holds))
}

/// The tokens of `input`, nested blocks flattened into their brackets.
fn flatten(input: &mut Parser<'_>, out: &mut Vec<Token>) -> Result<(), ()> {
    let mut space_before = false;
    loop {
        let start = input.position();
        let Ok(token) = input.next_including_whitespace().cloned() else {
            return Ok(());
        };
        let (tok, block) = match &token {
            CssToken::WhiteSpace(_) => {
                space_before = true;
                continue;
            }
            CssToken::Ident(name) => (Tok::Ident(name.to_lowercase()), None),
            CssToken::Number { .. } => (Tok::Number(number_of(input.slice_from(start))), None),
            CssToken::Dimension { unit, .. } => {
                let unit = unit.to_lowercase();
                (
                    Tok::Dimension(number_of(input.slice_from(start)), unit),
                    None,
                )
            }
            CssToken::Delim(c) => (Tok::Delim(*c), None),
            CssToken::Colon => (Tok::Colon, None),
            CssToken::Comma => (Tok::Comma, None),
            CssToken::ParenthesisBlock => (Tok::Open, Some(Tok::Close)),
            CssToken::Function(_) => (Tok::Function, Some(Tok::Close)),
            CssToken::SquareBracketBlock => (Tok::OpenSquare, Some(Tok::CloseSquare)),
            CssToken::CloseParenthesis => (Tok::Close, None),
            CssToken::CloseSquareBracket => (Tok::CloseSquare, None),
            CssToken::Semicolon
            | CssToken::CurlyBracketBlock
            | CssToken::BadString(_)
            | CssToken::BadUrl(_) => return Err(()),
            _ => (Tok::Other, None),
        };
        out.push(Token {
            tok,
            space_before: std::mem::take(&mut space_before),
        });
        if let Some(close) = block {
            let mut content_end = None;
            input
                .parse_nested_block(|inner| {
                    let read = flatten(inner, out).map_err(|()| ParseError::<()>::custom(()));
                    content_end = Some(inner.position());
                    read
                })
                .map_err(|_| ())?;
            // A block the list's end closes has no closing token: its condition is unbalanced.
            if content_end != Some(input.position()) {
                out.push(Token {
                    tok: close,
                    space_before: false,
                });
            }
        }
    }
}

/// The queries of a list: its tokens split at its commas outside brackets.
fn split(tokens: &[Token]) -> Vec<&[Token]> {
    let mut queries = Vec::new();
    let mut closers: Vec<&Tok> = Vec::new();
    let mut from = 0;
    for (at, token) in tokens.iter().enumerate() {
        match &token.tok {
            Tok::Comma if closers.is_empty() => {
                queries.push(&tokens[from..at]);
                from = at + 1;
            }
            Tok::Function | Tok::Open => closers.push(&Tok::Close),
            Tok::OpenSquare => closers.push(&Tok::CloseSquare),
            close @ (Tok::Close | Tok::CloseSquare) if closers.last() == Some(&close) => {
                closers.pop();
            }
            _ => {}
        }
    }
    queries.push(&tokens[from..]);
    queries
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prefix {
    Not,
    Only,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MediaType {
    All,
    Print,
    Screen,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Operator {
    And,
    Or,
    Not,
}

/// A media query.
#[derive(Debug)]
struct Query {
    prefix: Option<Prefix>,
    media_type: MediaType,
    condition: Option<Condition>,
}

/// A condition: its parts joined by its operator (none: one part).
#[derive(Debug)]
struct Condition {
    operator: Option<Operator>,
    children: Vec<Part>,
}

#[derive(Debug)]
enum Part {
    Feature(Feature),
    Condition(Condition),
}

/// A comparison of a range's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

impl Op {
    fn len(self) -> usize {
        match self {
            Op::Le | Op::Ge => 2,
            Op::Lt | Op::Gt | Op::Eq => 1,
        }
    }

    /// The comparison seen from the other side.
    fn flipped(self) -> Self {
        match self {
            Op::Lt => Op::Gt,
            Op::Le => Op::Ge,
            Op::Gt => Op::Lt,
            Op::Ge => Op::Le,
            Op::Eq => Op::Eq,
        }
    }
}

/// A media feature as written.
#[derive(Debug)]
enum Feature {
    /// `(name)`.
    Boolean(String),
    /// `(name: value)`, `min-` or `max-` taken off its name.
    Value {
        min_max: Option<Op>,
        name: String,
        value: Tok,
    },
    /// `(name < value)`, `(value <= name < value)`.
    Range {
        left: Option<Tok>,
        left_op: Option<Op>,
        name: String,
        right_op: Option<Op>,
        right: Option<Tok>,
    },
}

fn is_ident(token: Option<&Token>, word: &str) -> bool {
    matches!(token, Some(Token { tok: Tok::Ident(found), .. }) if found == word)
}

/// A media query read; none for one that does not parse.
fn query(tokens: &[Token]) -> Option<Query> {
    let first = tokens.first()?;
    if first.tok == Tok::Open {
        return Some(Query {
            prefix: None,
            media_type: MediaType::All,
            condition: Some(condition(tokens, true, None)?),
        });
    }
    let Tok::Ident(word) = &first.tok else {
        return None;
    };
    let mut prefix = match word.as_str() {
        "only" => Some(Prefix::Only),
        "not" => Some(Prefix::Not),
        _ => None,
    };
    let at = usize::from(prefix.is_some());
    let next = tokens.get(at)?;
    let Tok::Ident(kind) = &next.tok else {
        if prefix == Some(Prefix::Not) && next.tok == Tok::Open {
            let inner = condition(&tokens[at..], true, None)?;
            return Some(Query {
                prefix: None,
                media_type: MediaType::All,
                condition: Some(Condition {
                    operator: Some(Operator::Not),
                    children: vec![Part::Condition(inner)],
                }),
            });
        }
        return None;
    };
    let media_type = match kind.as_str() {
        "all" => MediaType::All,
        "print" => MediaType::Print,
        "screen" => MediaType::Screen,
        "tty" | "tv" | "projection" | "handheld" | "braille" | "embossed" | "aural" | "speech" => {
            prefix = if prefix == Some(Prefix::Not) {
                None
            } else {
                Some(Prefix::Not)
            };
            MediaType::All
        }
        _ => return None,
    };
    if at + 1 == tokens.len() {
        return Some(Query {
            prefix,
            media_type,
            condition: None,
        });
    }
    if !is_ident(tokens.get(at + 1), "and") {
        return None;
    }
    let condition = if is_ident(tokens.get(at + 2), "not") {
        Condition {
            operator: Some(Operator::Not),
            children: vec![Part::Condition(condition(
                tokens.get(at + 3..)?,
                false,
                None,
            )?)],
        }
    } else {
        condition(tokens.get(at + 2..)?, false, None)?
    };
    Some(Query {
        prefix,
        media_type,
        condition: Some(condition),
    })
}

/// A condition read: a parenthesized feature or condition, then more joined by `operator`.
fn condition(tokens: &[Token], or_allowed: bool, operator: Option<Operator>) -> Option<Condition> {
    let first = tokens.first()?;
    if first.tok != Tok::Open {
        return None;
    }
    let mut end = tokens.len() - 1;
    let mut deepest = 0;
    let mut depth = 0i32;
    for (at, token) in tokens.iter().enumerate() {
        match token.tok {
            Tok::Open => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            Tok::Close => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            end = at;
            break;
        }
    }
    if depth != 0 {
        return None;
    }
    let group = &tokens[..=end];
    let part = if deepest == 1 {
        Part::Feature(feature(group)?)
    } else if is_ident(group.get(1), "not") {
        Part::Condition(condition(
            group.get(2..group.len() - 1)?,
            true,
            Some(Operator::Not),
        )?)
    } else {
        Part::Condition(condition(group.get(1..group.len() - 1)?, true, None)?)
    };
    if end == tokens.len() - 1 {
        return Some(Condition {
            operator,
            children: vec![part],
        });
    }
    let joint = match &tokens[end + 1].tok {
        Tok::Ident(word) if word == "and" => Operator::And,
        Tok::Ident(word) if word == "or" => Operator::Or,
        _ => return None,
    };
    if operator.is_some_and(|operator| operator != joint) || (joint == Operator::Or && !or_allowed)
    {
        return None;
    }
    let rest = condition(tokens.get(end + 2..)?, or_allowed, Some(joint))?;
    let mut children = vec![part];
    children.extend(rest.children);
    Some(Condition {
        operator: Some(joint),
        children,
    })
}

/// A parenthesized feature read; none for one that does not parse.
fn feature(tokens: &[Token]) -> Option<Feature> {
    if tokens.first()?.tok != Tok::Open || tokens.last()?.tok != Tok::Close {
        return None;
    }
    let mut read: Vec<Token> = vec![tokens[0].clone()];
    let mut at = 1;
    while at < tokens.len() {
        if at + 2 < tokens.len()
            && let (Tok::Number(numerator), Tok::Delim('/'), Tok::Number(denominator)) =
                (&tokens[at].tok, &tokens[at + 1].tok, &tokens[at + 2].tok)
            && *numerator > 0.0
            && *denominator > 0.0
        {
            read.push(Token {
                tok: Tok::Ratio(*numerator, *denominator),
                space_before: tokens[at].space_before,
            });
            at += 3;
            continue;
        }
        read.push(tokens[at].clone());
        at += 1;
    }
    if let Tok::Ident(name) = &read[1].tok
        && read.len() == 3
    {
        return Some(Feature::Boolean(name.clone()));
    }
    if read.len() == 5
        && let Tok::Ident(name) = &read[1].tok
        && read[2].tok == Tok::Colon
    {
        let value = &read[3].tok;
        if !matches!(
            value,
            Tok::Number(_) | Tok::Dimension(..) | Tok::Ratio(..) | Tok::Ident(_)
        ) {
            return None;
        }
        let (min_max, name) = if let Some(name) = name.strip_prefix("min-") {
            (Some(Op::Ge), name)
        } else if let Some(name) = name.strip_prefix("max-") {
            (Some(Op::Le), name)
        } else {
            (None, name.as_str())
        };
        return Some(Feature::Value {
            min_max,
            name: name.to_string(),
            value: value.clone(),
        });
    }
    if read.len() >= 5 {
        return range(&read);
    }
    None
}

/// Whether a token is a value a range compares: a number, a length, a ratio or `infinite`.
fn is_range_value(tok: &Tok) -> bool {
    matches!(tok, Tok::Number(_) | Tok::Dimension(..) | Tok::Ratio(..))
        || *tok == Tok::Ident("infinite".into())
}

/// The comparison a `<` or `>` at `at` makes, with an `=` written right after it.
fn comparison(tokens: &[Token], at: usize) -> Option<Op> {
    let equals_after = matches!(
        tokens.get(at + 1),
        Some(Token {
            tok: Tok::Delim('='),
            space_before: false
        })
    );
    match tokens.get(at)?.tok {
        Tok::Delim('<') if equals_after => Some(Op::Le),
        Tok::Delim('<') => Some(Op::Lt),
        Tok::Delim('>') if equals_after => Some(Op::Ge),
        Tok::Delim('>') => Some(Op::Gt),
        _ => None,
    }
}

/// A range feature read; none for one that does not parse.
fn range(tokens: &[Token]) -> Option<Feature> {
    let value_first = is_range_value(&tokens[1].tok);
    let op = match tokens[2].tok {
        Tok::Delim('=') => Op::Eq,
        Tok::Delim('<' | '>') => comparison(tokens, 2)?,
        _ => return None,
    };
    let (mut left, mut left_op, mut right_op, mut right) = (None, None, None, None);
    let name;
    let after = 2 + op.len();
    if value_first {
        left_op = Some(op);
        left = Some(tokens[1].tok.clone());
        let Tok::Ident(named) = &tokens.get(after)?.tok else {
            return None;
        };
        name = named.clone();
        if tokens.len() >= 7 {
            let Tok::Delim(_) = tokens.get(after + 1)?.tok else {
                return None;
            };
            let second = comparison(tokens, after + 1)?;
            let at = after + 1 + second.len();
            if at + 2 != tokens.len() {
                return None;
            }
            right_op = Some(second);
            right = Some(tokens[at].tok.clone());
        } else if after + 2 != tokens.len() {
            return None;
        }
    } else {
        let Tok::Ident(named) = &tokens[1].tok else {
            return None;
        };
        name = named.clone();
        right_op = Some(op);
        right = Some(tokens.get(after)?.tok.clone());
    }
    let left = left.filter(is_range_value);
    let right = right.filter(is_range_value);
    let valid = match (&left, &right) {
        (Some(_), Some(_)) => matches!(
            (left_op, right_op),
            (Some(Op::Lt | Op::Le), Some(Op::Lt | Op::Le))
                | (Some(Op::Gt | Op::Ge), Some(Op::Gt | Op::Ge))
        ),
        (None, Some(_)) => left_op.is_none() && right_op.is_some(),
        (Some(_), None) => left_op.is_some() && right_op.is_none(),
        (None, None) => false,
    };
    valid.then_some(Feature::Range {
        left,
        left_op,
        name,
        right_op,
        right,
    })
}

impl Query {
    /// Whether the query holds for the browser read as.
    fn holds(self) -> bool {
        let condition = self.condition;
        if self.prefix == Some(Prefix::Not) {
            return self.media_type == MediaType::Print
                || condition.is_some_and(|condition| {
                    let truth = condition.truth();
                    !truth.invalid && !truth.holds
                });
        }
        self.media_type != MediaType::Print
            && condition.is_none_or(|condition| condition.truth().holds)
    }
}

/// What a condition comes to.
#[derive(Clone, Copy)]
struct Truth {
    holds: bool,
    invalid: bool,
}

impl Part {
    fn truth(&self) -> Truth {
        match self {
            Part::Feature(feature) => match feature.holds() {
                Some(holds) => Truth {
                    holds,
                    invalid: false,
                },
                None => Truth {
                    holds: false,
                    invalid: true,
                },
            },
            Part::Condition(condition) => condition.truth(),
        }
    }
}

impl Condition {
    /// What the condition comes to.
    fn truth(&self) -> Truth {
        match self.operator {
            Some(Operator::Not) => {
                let inner = self.children.first().map_or(
                    Truth {
                        holds: false,
                        invalid: false,
                    },
                    Part::truth,
                );
                Truth {
                    holds: !inner.invalid && !inner.holds,
                    invalid: inner.invalid,
                }
            }
            Some(Operator::And) => self.children.iter().map(Part::truth).fold(
                Truth {
                    holds: true,
                    invalid: false,
                },
                |all, part| Truth {
                    holds: all.holds && part.holds,
                    invalid: all.invalid || part.invalid,
                },
            ),
            None | Some(Operator::Or) => self.children.iter().map(Part::truth).fold(
                Truth {
                    holds: false,
                    invalid: false,
                },
                |any, part| Truth {
                    holds: any.holds || part.holds,
                    invalid: any.invalid || part.invalid,
                },
            ),
        }
    }
}

/// A feature's value converted: a length in px, a resolution in dppx.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(f64),
    Length(f64),
    Resolution(f64),
    /// A time or a frequency, which no feature takes.
    Other,
    Ratio(f64, f64),
    Infinite,
    Ident(String),
}

/// A number rounded to 3 decimals.
fn rounded(number: f64) -> f64 {
    (number * 1000.0).round() / 1000.0
}

/// The px a length unit stands for (the packages' fixed factors).
fn px_per(unit: &str) -> Option<f64> {
    Some(match unit {
        "em" | "rem" | "lh" | "rlh" | "ic" | "pc" | "pt" => 16.0,
        "ex" | "ch" => 8.0,
        "cap" => 11.0,
        "vw" | "vmax" | "vi" => 19.2,
        "vh" | "vmin" | "vb" => 10.8,
        "cm" => 37.795_275_59,
        "mm" => 0.037_795_275_59,
        "in" => 96.0,
        "q" => 0.009_448_818_898,
        _ => return None,
    })
}

fn value_of(tok: &Tok) -> Value {
    match tok {
        Tok::Number(number) => Value::Number(*number),
        Tok::Dimension(number, unit) => match unit.as_str() {
            "px" => Value::Length(*number),
            "s" | "ms" | "hz" | "khz" => Value::Other,
            "dpi" => Value::Resolution(rounded(0.010_416_666_7 * number)),
            "dpcm" => Value::Resolution(rounded(0.026_458_333_3 * number)),
            "dppx" | "x" => Value::Resolution(*number),
            unit => match px_per(unit) {
                Some(px) => Value::Length(rounded(number * px)),
                None => Value::Ident("{never}".into()),
            },
        },
        Tok::Ident(word) if word == "infinite" => Value::Infinite,
        Tok::Ident(word) => Value::Ident(word.clone()),
        Tok::Ratio(numerator, denominator) => Value::Ratio(*numerator, *denominator),
        _ => Value::Other,
    }
}

/// The values a discrete feature takes.
fn discrete_values(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "any-hover" | "hover" => &["none", "hover"],
        "any-pointer" | "pointer" => &["none", "coarse", "fine"],
        "color-gamut" | "video-color-gamut" => &["srgb", "p3", "rec2020"],
        "grid" => &["0", "1"],
        "overflow-block" => &["none", "scroll", "paged"],
        "overflow-inline" => &["none", "scroll"],
        "scan" => &["interlace", "progressive"],
        "update" => &["none", "slow", "fast"],
        "display-mode" => &["fullscreen", "standalone", "minimal-ui", "browser"],
        "dynamic-range" | "video-dynamic-range" => &["standard", "high"],
        "environment-blending" => &["opaque", "additive", "subtractive"],
        "forced-colors" => &["none", "active"],
        "inverted-colors" => &["none", "inverted"],
        "nav-controls" => &["none", "back"],
        "prefers-color-scheme" => &["light", "dark"],
        "prefers-contrast" => &["no-preference", "less", "more", "custom"],
        "prefers-reduced-data" | "prefers-reduced-motion" | "prefers-reduced-transparency" => {
            &["no-preference", "reduce"]
        }
        "scripting" => &["none", "initial-only", "enabled"],
        _ => return None,
    })
}

/// Whether a discrete feature (not `grid` or `color-gamut`) takes `value` in the browser read as.
fn discrete_holds(name: &str, value: &str) -> bool {
    match name {
        "dynamic-range" | "video-dynamic-range" => value != "high",
        "video-color-gamut" => true,
        _ => {
            let own = match name {
                "any-hover" | "hover" => "hover",
                "any-pointer" | "pointer" => "fine",
                "overflow-block" | "overflow-inline" => "scroll",
                "scan" => "progressive",
                "update" => "fast",
                "display-mode" => "browser",
                "environment-blending" => "opaque",
                "forced-colors" | "inverted-colors" => "none",
                "nav-controls" => "back",
                "prefers-color-scheme" => "light",
                "scripting" => "enabled",
                _ => "no-preference",
            };
            value == own
        }
    }
}

/// What a range of numbers takes.
type Span = (bool, f64, f64, bool);

/// A number feature's value in the browser read as; none for a feature that is no number.
fn number_feature(name: &str) -> Option<f64> {
    Some(match name {
        "width" => 1280.0,
        "height" => 839.0,
        "device-width" => 1920.0,
        "device-height" => 1080.0,
        "color" => 8.0,
        "color-index" | "monochrome" => 0.0,
        "resolution" | "horizontal-viewport-segments" | "vertical-viewport-segments" => 1.0,
        _ => return None,
    })
}

/// A ratio feature's value in the browser read as.
fn ratio_feature(name: &str) -> Option<f64> {
    Some(match name {
        "aspect-ratio" => 1280.0 / 839.0,
        "device-aspect-ratio" => 1920.0 / 1080.0,
        _ => return None,
    })
}

/// Whether `value` lies in `span`.
fn within(value: f64, (low_in, low, high, high_in): Span) -> bool {
    !(value.is_nan()
        || value < low
        || value > high
        || (low == value && !low_in)
        || (high == value && !high_in))
}

/// What a number feature compares a value as; none for one it does not take.
fn number_of_value(name: &str, value: &Value) -> Option<f64> {
    match (name, value) {
        ("resolution", Value::Infinite) => Some(f64::INFINITY),
        (_, Value::Infinite) => None,
        (
            "color"
            | "color-index"
            | "monochrome"
            | "horizontal-viewport-segments"
            | "vertical-viewport-segments",
            Value::Number(number),
        ) if number.fract() == 0.0 => Some(*number),
        ("resolution", Value::Resolution(dppx)) => Some(*dppx),
        ("width" | "height" | "device-width" | "device-height", Value::Length(px)) => Some(*px),
        ("width" | "height" | "device-width" | "device-height", Value::Number(number))
            if *number == 0.0 =>
        {
            Some(0.0)
        }
        _ => None,
    }
}

/// What a ratio feature compares a value as; none for one it does not take.
fn ratio_of_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) if *number > 0.0 => Some(*number),
        Value::Ratio(numerator, denominator) => Some(numerator / denominator),
        _ => None,
    }
}

/// A feature simplified: what it compares and how.
enum Simple {
    Boolean,
    Equals(Value),
    Single(Op, Value),
    Double(Op, Value, Op, Value),
}

/// Whether a feature names one the packages know.
fn is_feature(name: &str) -> bool {
    number_feature(name).is_some()
        || ratio_feature(name).is_some()
        || discrete_values(name).is_some()
}

fn is_range(name: &str) -> bool {
    number_feature(name).is_some() || ratio_feature(name).is_some()
}

impl Feature {
    /// The feature simplified, by its name; none for one not valid.
    fn simplified(&self) -> Option<(&str, Simple)> {
        match self {
            Feature::Boolean(name) if name == "orientation" => Some((
                "aspect-ratio",
                Simple::Double(
                    Op::Lt,
                    Value::Ratio(0.0, 1.0),
                    Op::Lt,
                    Value::Ratio(f64::INFINITY, 1.0),
                ),
            )),
            Feature::Boolean(name) => is_feature(name).then_some((name.as_str(), Simple::Boolean)),
            Feature::Value {
                min_max,
                name,
                value,
            } if name == "orientation" => match (min_max, value) {
                (None, Tok::Ident(word)) if word == "portrait" => Some((
                    "aspect-ratio",
                    Simple::Single(Op::Le, Value::Ratio(1.0, 1.0)),
                )),
                (None, Tok::Ident(word)) if word == "landscape" => Some((
                    "aspect-ratio",
                    Simple::Single(Op::Ge, Value::Ratio(1.0, 1.0)),
                )),
                _ => None,
            },
            Feature::Value {
                min_max,
                name,
                value,
            } => match min_max {
                None if is_feature(name) => Some((name.as_str(), Simple::Equals(value_of(value)))),
                Some(op) if is_range(name) => {
                    Some((name.as_str(), Simple::Single(*op, value_of(value))))
                }
                _ => None,
            },
            Feature::Range {
                left,
                left_op,
                name,
                right_op,
                right,
            } => {
                if !is_range(name) {
                    return None;
                }
                let simple = match (left, left_op, right, right_op) {
                    (Some(left), Some(left_op), Some(right), Some(right_op)) => {
                        if matches!(left_op, Op::Lt | Op::Le) {
                            Simple::Double(*left_op, value_of(left), *right_op, value_of(right))
                        } else {
                            let low = if *right_op == Op::Gt { Op::Lt } else { Op::Le };
                            let high = if *left_op == Op::Gt { Op::Lt } else { Op::Le };
                            Simple::Double(low, value_of(right), high, value_of(left))
                        }
                    }
                    (Some(left), Some(Op::Eq), None, _) => Simple::Equals(value_of(left)),
                    (Some(left), Some(op), None, _) => Simple::Single(op.flipped(), value_of(left)),
                    (_, _, Some(right), Some(Op::Eq)) => Simple::Equals(value_of(right)),
                    (_, _, Some(right), Some(op)) => Simple::Single(*op, value_of(right)),
                    _ => return None,
                };
                Some((name.as_str(), simple))
            }
        }
    }

    /// Whether the feature holds in the browser read as; none for one that is invalid.
    fn holds(&self) -> Option<bool> {
        let (name, simple) = self.simplified()?;
        if let Some(values) = discrete_values(name) {
            return match simple {
                Simple::Boolean => Some(match name {
                    "color-gamut" => true,
                    "grid" => false,
                    _ => values
                        .iter()
                        .any(|value| *value != "none" && discrete_holds(name, value)),
                }),
                Simple::Equals(Value::Number(number)) if name == "grid" => {
                    if number == 0.0 {
                        Some(true)
                    } else if number == 1.0 {
                        Some(false)
                    } else {
                        None
                    }
                }
                Simple::Equals(Value::Ident(value))
                    if name != "grid" && values.contains(&value.as_str()) =>
                {
                    Some(if name == "color-gamut" {
                        value == "srgb"
                    } else {
                        discrete_holds(name, &value)
                    })
                }
                _ => None,
            };
        }
        if let Some(own) = ratio_feature(name) {
            let span = match simple {
                Simple::Boolean => (false, 0.0, f64::INFINITY, true),
                Simple::Equals(value) => {
                    let ratio = ratio_of_value(&value)?;
                    (true, ratio, ratio, true)
                }
                Simple::Single(op, value) => {
                    let ratio = ratio_of_value(&value)?;
                    match op {
                        Op::Lt => (true, f64::NEG_INFINITY, ratio, false),
                        Op::Le => (true, f64::NEG_INFINITY, ratio, true),
                        Op::Gt => (false, ratio, f64::INFINITY, true),
                        Op::Ge | Op::Eq => (true, ratio, f64::INFINITY, true),
                    }
                }
                Simple::Double(low_op, low, high_op, high) => (
                    matches!(low_op, Op::Le | Op::Ge),
                    ratio_of_value(&low)?,
                    ratio_of_value(&high)?,
                    matches!(high_op, Op::Le | Op::Ge),
                ),
            };
            return Some(within(own, span));
        }
        let own = number_feature(name)?;
        let span = match simple {
            Simple::Boolean => (false, 0.0, f64::INFINITY, true),
            Simple::Equals(value) => {
                let number = number_of_value(name, &value)?;
                (true, number, number, true)
            }
            Simple::Single(op, value) => {
                let number = number_of_value(name, &value)?;
                match op {
                    Op::Lt => (true, f64::NEG_INFINITY, number, false),
                    Op::Le => (true, f64::NEG_INFINITY, number, true),
                    Op::Gt => (false, number, f64::INFINITY, true),
                    Op::Ge | Op::Eq => (true, number, f64::INFINITY, true),
                }
            }
            Simple::Double(low_op, low, high_op, high) => (
                low_op == Op::Le,
                number_of_value(name, &low)?,
                number_of_value(name, &high)?,
                high_op == Op::Le,
            ),
        };
        Some(within(own, span))
    }
}
