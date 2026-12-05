//! Selectors of an element by itself, matched by the pass itself.

/// The longest tag or attribute name indexed.
const INDEXED_LEN: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Is(String),
    Starts(String),
    Holds(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Test {
    /// Which of the watched attributes.
    attribute: usize,
    /// Under `:not()`.
    negated: bool,
    value: Option<Value>,
    /// The value in any ASCII case.
    any_case: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Compound {
    /// The selector it is an alternative of.
    mark: usize,
    /// The tags it is not (`:not(tag)`).
    not_tags: Vec<String>,
    tests: Vec<Test>,
}

/// A set of such selectors, each given a mark when added.
#[derive(Debug, Default)]
pub(crate) struct ElementSelectors {
    written: Vec<String>,
    /// The attribute names the selectors read, each once.
    watched: Vec<String>,
    /// Watched attributes by the length of their name.
    watched_by_len: Vec<Vec<usize>>,
    compounds: Vec<Compound>,
    /// The compounds that name a tag, by the tag's length.
    by_tag: Vec<Vec<(String, usize)>>,
    /// The compounds that name none, by an attribute they need there.
    by_attribute: Vec<Vec<usize>>,
}

/// The watched attributes an element carries, with their values.
#[derive(Debug, Default)]
pub(crate) struct Carried {
    values: Vec<Option<String>>,
    /// Which are set, to clear them for the next element.
    set: Vec<usize>,
}

impl Carried {
    fn sized(&mut self, watched: usize) {
        if self.values.len() != watched {
            self.values = vec![None; watched];
            self.set.clear();
        }
    }

    /// Nothing carried: the next element's.
    pub(crate) fn clear(&mut self) {
        for at in self.set.drain(..) {
            self.values[at] = None;
        }
    }

    /// The element carries the watched attribute `at`; the first of a name counts, as a browser
    /// reads it.
    pub(crate) fn carry(&mut self, at: usize, value: impl FnOnce() -> String) {
        if self.values[at].is_none() {
            self.values[at] = Some(value());
            self.set.push(at);
        }
    }

    /// The value carried for `at`, back to who lent it.
    pub(crate) fn take_back(&mut self, at: usize) -> Option<String> {
        self.set.retain(|set| *set != at);
        self.values[at].take()
    }
}

fn index<T>(by_len: &mut Vec<Vec<T>>, len: usize) -> &mut Vec<T> {
    let at = len.min(INDEXED_LEN);
    if by_len.len() <= at {
        by_len.resize_with(at + 1, Vec::new);
    }
    &mut by_len[at]
}

fn indexed<T>(by_len: &[Vec<T>], len: usize) -> &[T] {
    by_len.get(len.min(INDEXED_LEN)).map_or(&[], Vec::as_slice)
}

impl ElementSelectors {
    /// Adds `written`, when it is a selector of an element by itself: its mark.
    pub(crate) fn add(&mut self, written: &str) -> Result<Option<usize>, String> {
        if let Some(mark) = self.written.iter().position(|w| w == written) {
            return Ok(Some(mark));
        }
        let Some(alternatives) = read(written)? else {
            return Ok(None);
        };
        let mark = self.written.len();
        self.written.push(written.to_string());
        for (tag, not_tags, tests) in alternatives {
            let tests: Vec<Test> = tests
                .into_iter()
                .map(|t| Test {
                    attribute: self.watch(&t.name),
                    negated: t.negated,
                    value: t.value,
                    any_case: t.any_case,
                })
                .collect();
            let compound = self.compounds.len();
            if let Some(tag) = tag {
                index(&mut self.by_tag, tag.len()).push((tag, compound));
            } else {
                let needed = tests
                    .iter()
                    .find(|t| !t.negated)
                    .expect("a compound with no tag needs an attribute")
                    .attribute;
                self.by_attribute[needed].push(compound);
            }
            self.compounds.push(Compound {
                mark,
                not_tags,
                tests,
            });
        }
        Ok(Some(mark))
    }

    fn watch(&mut self, name: &str) -> usize {
        if let Some(at) = self.watched.iter().position(|w| w == name) {
            return at;
        }
        let at = self.watched.len();
        self.watched.push(name.to_string());
        self.by_attribute.push(Vec::new());
        index(&mut self.watched_by_len, name.len()).push(at);
        at
    }

    /// Which watched attribute `name` (lower case) is, when it is one.
    pub(crate) fn watched(&self, name: &str) -> Option<usize> {
        indexed(&self.watched_by_len, name.len())
            .iter()
            .copied()
            .find(|at| self.watched[*at] == name)
    }

    /// `carried` made ready for an element's attributes.
    pub(crate) fn ready(&self, carried: &mut Carried) {
        carried.sized(self.watched.len());
        carried.clear();
    }

    /// The marks of the selectors that find an element of `tag` (lower case) carrying `carried`,
    /// each once, into `found`.
    pub(crate) fn find(&self, tag: &str, carried: &Carried, found: &mut Vec<usize>) {
        found.clear();
        for (named, compound) in indexed(&self.by_tag, tag.len()) {
            if named == tag {
                self.ask(*compound, tag, carried, found);
            }
        }
        for attribute in &carried.set {
            for compound in &self.by_attribute[*attribute] {
                self.ask(*compound, tag, carried, found);
            }
        }
    }

    fn ask(&self, compound: usize, tag: &str, carried: &Carried, found: &mut Vec<usize>) {
        let compound = &self.compounds[compound];
        if !found.contains(&compound.mark)
            && !compound.not_tags.iter().any(|not| not == tag)
            && compound
                .tests
                .iter()
                .all(|t| t.holds(carried.values[t.attribute].as_deref()) != t.negated)
        {
            found.push(compound.mark);
        }
    }
}

impl Test {
    fn holds(&self, carried: Option<&str>) -> bool {
        let Some(carried) = carried else {
            return false;
        };
        let same = |a: &str, b: &str| {
            if self.any_case {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        };
        match &self.value {
            None => true,
            Some(Value::Is(want)) => same(carried, want),
            Some(Value::Starts(want)) => carried
                .get(..want.len())
                .is_some_and(|start| same(start, want)),
            Some(Value::Holds(want)) if want.is_empty() => false,
            Some(Value::Holds(want)) if !self.any_case => carried.contains(want.as_str()),
            Some(Value::Holds(want)) => carried
                .as_bytes()
                .windows(want.len())
                .any(|part| part.eq_ignore_ascii_case(want.as_bytes())),
        }
    }
}

/// An attribute test as written.
struct Written {
    name: String,
    negated: bool,
    value: Option<Value>,
    any_case: bool,
}

/// A compound as written: its tag, the tags it is not, and its attribute tests.
type Alternative = (Option<String>, Vec<String>, Vec<Written>);

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl Reader<'_> {
    fn space(&mut self) {
        while self.rest.first().is_some_and(u8::is_ascii_whitespace) {
            self.rest = &self.rest[1..];
        }
    }

    fn take(&mut self, start: &str) -> bool {
        let taken = self.rest.starts_with(start.as_bytes());
        if taken {
            self.rest = &self.rest[start.len()..];
        }
        taken
    }

    fn name(&mut self) -> String {
        let len = self.rest.iter().take_while(|b| is_name(**b)).count();
        let (name, rest) = self.rest.split_at(len);
        self.rest = rest;
        String::from_utf8_lossy(name).to_ascii_lowercase()
    }

    /// A value, bare or quoted; `None` when it is cut short.
    fn value(&mut self) -> Option<String> {
        let quote = if let Some(q @ (b'"' | b'\'')) = self.rest.first() {
            *q
        } else {
            let len = self.rest.iter().take_while(|b| is_name(**b)).count();
            let (value, rest) = self.rest.split_at(len);
            self.rest = rest;
            return (len > 0).then(|| String::from_utf8_lossy(value).into_owned());
        };
        let len = self.rest[1..].iter().position(|b| *b == quote)?;
        let value = String::from_utf8_lossy(&self.rest[1..=len]).into_owned();
        self.rest = &self.rest[len + 2..];
        // An escape is no part of what the pass reads.
        (!value.contains('\\')).then_some(value)
    }

    /// `[name]`, `[name=value]`, `[name^=value]`, `[name*=value]`, with `i` or `s` after the value.
    fn attribute(&mut self, negated: bool) -> Result<Option<Written>, String> {
        if !self.take("[") {
            return Ok(None);
        }
        self.space();
        let name = self.name();
        self.space();
        if name.is_empty() {
            return Ok(None);
        }
        let mut written = Written {
            name,
            negated,
            value: None,
            any_case: false,
        };
        if !self.take("]") {
            let kind: fn(String) -> Value = if self.take("=") {
                Value::Is
            } else if self.take("^=") {
                Value::Starts
            } else if self.take("*=") {
                Value::Holds
            } else {
                return Ok(None);
            };
            self.space();
            let Some(value) = self.value() else {
                return Ok(None);
            };
            written.value = Some(kind(value));
            self.space();
            if self.take("i") || self.take("I") {
                written.any_case = true;
            } else if self.take("s") || self.take("S") {
                // Case as written, which it is.
            }
            self.space();
            if !self.take("]") {
                return Err("an attribute test is left open".into());
            }
        }
        Ok(Some(written))
    }

    /// One compound, up to a comma or the end.
    fn compound(&mut self) -> Result<Option<Alternative>, String> {
        self.space();
        let tag = self.name();
        let (mut not_tags, mut tests) = (Vec::new(), Vec::new());
        loop {
            if self.take(":not(") {
                self.space();
                if self.rest.first() == Some(&b'[') {
                    let Some(test) = self.attribute(true)? else {
                        return Ok(None);
                    };
                    tests.push(test);
                } else {
                    let not = self.name();
                    if not.is_empty() {
                        return Ok(None);
                    }
                    not_tags.push(not);
                }
                self.space();
                if !self.take(")") {
                    return Ok(None);
                }
            } else if self.rest.first() == Some(&b'[') {
                let Some(test) = self.attribute(false)? else {
                    return Ok(None);
                };
                tests.push(test);
            } else {
                break;
            }
        }
        self.space();
        let ended = self.rest.is_empty() || self.rest[0] == b',';
        let anchored = !tag.is_empty() || tests.iter().any(|t| !t.negated);
        Ok((ended && anchored).then(|| ((!tag.is_empty()).then_some(tag), not_tags, tests)))
    }
}

/// `written` as alternatives, when each is a compound of an element by itself.
fn read(written: &str) -> Result<Option<Vec<Alternative>>, String> {
    let mut reader = Reader {
        rest: written.as_bytes(),
    };
    let mut alternatives = Vec::new();
    loop {
        let Some(compound) = reader.compound()? else {
            return Ok(None);
        };
        alternatives.push(compound);
        if !reader.take(",") {
            return Ok(Some(alternatives));
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/inspect/select.rs"]
mod tests;
