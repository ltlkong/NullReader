//! Custom properties (CSS Variables 1), read with the looks (looks.rs).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::rc::Rc;

use cssparser::{ParseError, Parser, Token};

use super::looks::{Keyword, keyword};
use super::sheets::rest_of;

/// The longest value a substitution gives: past this it is invalid.
const MOST_SUBSTITUTED_BYTES: usize = 16 * 1024;

/// The most custom properties one value's computing waits on, each on the next.
const MOST_NESTED: usize = 64;

/// The custom properties of the page's elements, by scope.
#[derive(Default)]
pub(super) struct Variables<'v> {
    scopes: Vec<Scope<'v>>,
    /// The custom properties being computed, each by its scope, the last the one asked for last.
    computing: Vec<(usize, &'v str)>,
    /// Those found in a cycle.
    cyclic: HashSet<(usize, &'v str)>,
}

/// The custom properties one element declares.
struct Scope<'v> {
    /// The scope of the element's parent.
    parent: Option<usize>,
    /// The value each is declared with, by its name.
    declared: HashMap<&'v str, &'v str>,
    /// The value of each computed so far; none for one that has none.
    computed: HashMap<&'v str, Option<Value<'v>>>,
}

/// A custom property's computed value.
#[derive(Clone, Debug)]
pub(super) enum Value<'v> {
    /// As declared: it names no custom property.
    Written(&'v str),
    /// Its `var()` substituted.
    Substituted(Rc<str>),
}

impl Deref for Value<'_> {
    type Target = str;

    fn deref(&self) -> &str {
        match self {
            Value::Written(text) => text,
            Value::Substituted(text) => text,
        }
    }
}

/// How a substitution failed: the value is invalid.
struct Invalid;

impl<'v> Variables<'v> {
    /// A scope for the custom properties an element declares, within the scope of its parent
    /// (`parent`).
    pub(super) fn scope(
        &mut self,
        parent: Option<usize>,
        declared: HashMap<&'v str, &'v str>,
    ) -> usize {
        self.scopes.push(Scope {
            parent,
            declared,
            computed: HashMap::new(),
        });
        self.scopes.len() - 1
    }

    /// `text` with each `var()` in it substituted.
    pub(super) fn substitute<'t>(
        &mut self,
        at: Option<usize>,
        text: &'t str,
    ) -> Option<Cow<'t, str>> {
        if !names_var(text) {
            return Some(Cow::Borrowed(text));
        }
        let mut written = String::new();
        let mut input = Parser::new(text);
        self.substitute_into(at, &mut input, &mut written).ok()?;
        Some(Cow::Owned(written))
    }

    /// The value of the custom property `name` as an element in the scope `at` sees it.
    fn value(&mut self, at: Option<usize>, name: &str) -> Option<Value<'v>> {
        let mut scope = at;
        while let Some(here) = scope {
            if let Some((&declared, _)) = self.scopes[here].declared.get_key_value(name) {
                return self.computed(here, declared);
            }
            scope = self.scopes[here].parent;
        }
        None
    }

    /// The computed value of the custom property `name` the scope `at` declares (see the module's
    /// comment).
    fn computed(&mut self, at: usize, name: &'v str) -> Option<Value<'v>> {
        if let Some(value) = self.scopes[at].computed.get(name) {
            return value.clone();
        }
        if let Some(from) = self
            .computing
            .iter()
            .position(|&(scope, held)| scope == at && held == name)
        {
            let cycle: Vec<_> = self.computing[from..].to_vec();
            self.cyclic.extend(cycle);
            return None;
        }
        if self.computing.len() >= MOST_NESTED {
            return None;
        }
        let declared = self.scopes[at].declared[name];
        let value = match keyword(declared) {
            Some(Keyword::Initial) => None,
            Some(Keyword::Inherit | Keyword::Unset | Keyword::Revert) => {
                let parent = self.scopes[at].parent;
                self.value(parent, name)
            }
            None => {
                self.computing.push((at, name));
                let substituted = self.substitute(Some(at), declared);
                self.computing.pop();
                if self.cyclic.contains(&(at, name)) {
                    None
                } else {
                    substituted.map(|value| match value {
                        Cow::Borrowed(text) => Value::Written(text),
                        Cow::Owned(text) => Value::Substituted(text.into()),
                    })
                }
            }
        };
        self.scopes[at].computed.insert(name, value.clone());
        value
    }

    /// Writes what `input` holds to `written`, each `var()` in it, at any depth, substituted as an
    /// element in the scope `at` sees it.
    fn substitute_into(
        &mut self,
        at: Option<usize>,
        input: &mut Parser<'_>,
        written: &mut String,
    ) -> Result<(), Invalid> {
        /// What a token is to the substitution.
        enum Met {
            Var,
            Block,
            Other,
        }
        let mut from = input.position();
        loop {
            let start = input.position();
            let met = match input.next_including_whitespace_and_comments() {
                Err(_) => break,
                Ok(Token::Function(name)) if name.eq_ignore_ascii_case("var") => Met::Var,
                Ok(
                    Token::Function(_)
                    | Token::ParenthesisBlock
                    | Token::SquareBracketBlock
                    | Token::CurlyBracketBlock,
                ) => Met::Block,
                Ok(_) => Met::Other,
            };
            match met {
                Met::Var => {
                    written.push_str(input.slice(from..start));
                    let value = input
                        .parse_nested_block(|inner| Ok::<_, ParseError<()>>(self.var(at, inner)))
                        .map_err(|_| Invalid)??;
                    written.push_str(&value);
                    from = input.position();
                }
                Met::Block => {
                    written.push_str(input.slice(from..input.position()));
                    // What closes the block is written with what follows.
                    let mut inside_end = input.position();
                    input
                        .parse_nested_block(|inner| {
                            let substituted = self.substitute_into(at, inner, written);
                            inside_end = inner.position();
                            Ok::<_, ParseError<()>>(substituted)
                        })
                        .map_err(|_| Invalid)??;
                    from = inside_end;
                }
                Met::Other => {}
            }
            if written.len() > MOST_SUBSTITUTED_BYTES {
                return Err(Invalid);
            }
        }
        written.push_str(input.slice_from(from));
        if written.len() > MOST_SUBSTITUTED_BYTES {
            return Err(Invalid);
        }
        Ok(())
    }

    /// What a `var()` whose arguments `inner` holds stands for.
    fn var(&mut self, at: Option<usize>, inner: &mut Parser<'_>) -> Result<String, Invalid> {
        inner.skip_whitespace();
        let name = match inner.next() {
            Ok(Token::Ident(name)) if name.starts_with("--") => name.clone(),
            _ => {
                rest_of(inner);
                return Err(Invalid);
            }
        };
        inner.skip_whitespace();
        let fallback = match inner.next() {
            Err(_) => None,
            Ok(Token::Comma) => Some(rest_of(inner).trim()),
            Ok(_) => {
                rest_of(inner);
                return Err(Invalid);
            }
        };
        if let Some(value) = self.value(at, &name) {
            return Ok(value.to_string());
        }
        let fallback = fallback.ok_or(Invalid)?;
        self.substitute(at, fallback)
            .map(Cow::into_owned)
            .ok_or(Invalid)
    }
}

/// Whether a value may hold a `var()`: it names one, in any case.
fn names_var(text: &str) -> bool {
    text.as_bytes()
        .windows(4)
        .any(|four| four.eq_ignore_ascii_case(b"var("))
}
