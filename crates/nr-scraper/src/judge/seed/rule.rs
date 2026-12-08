//! A rule as a seed directory's `rules.yaml` writes it and Valkey keeps it (JSON of the same
//! shape).

use nr_shared::model::{CheckId, Means};
use serde::{Deserialize, Serialize};

use crate::judge::facts::Fact;
use crate::judge::ready::Runs;

/// What a document is: as the site sent it, or as a JavaScript engine drew it once its scripts ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentKind {
    /// As the site sent it.
    Sent,
    /// As a JavaScript engine drew it.
    Drawn,
}

/// What a rule's conditions are read of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Of {
    /// The reply and its document.
    #[default]
    Document,
    /// Each of a live page's own requests its site did not serve as asked
    /// ([`crate::judge::OwnRequest`]).
    OwnRequest,
}

impl Of {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `skip_serializing_if` passes the field by reference"
    )]
    fn is_document(&self) -> bool {
        *self == Of::Document
    }
}

/// One rule: what to look for, and what the page is when it is found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// The rule's name, given in a failure's message.
    pub id: String,
    /// The vendor a page came through when the rule holds (one of `vendors.yaml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// What the page is when the rule holds, in the seed's kebab case (`rate-limited`).
    #[serde(default, with = "seed_means", skip_serializing_if = "Option::is_none")]
    pub means: Option<Means>,
    /// The kind of check (one of `checks.yaml`); only with `challenged`, which names one, or
    /// `incomplete`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckId>,
    /// What the conditions are read of: the reply and its document, unless it says `own-request`.
    #[serde(default, skip_serializing_if = "Of::is_document")]
    pub of: Of,
    /// Conditions that must all hold.
    pub when: Vec<Condition>,
}

/// A judgement's [`Means`] as the seed writes it.
mod seed_means {
    use nr_shared::model::Means;
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};
    use strum::VariantArray as _;

    /// `means` as the seed spells it.
    fn name(means: Means) -> String {
        means.as_str().replace('_', "-")
    }

    #[expect(
        clippy::ref_option,
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `serialize_with` passes the field by reference"
    )]
    pub(super) fn serialize<S: Serializer>(means: &Option<Means>, s: S) -> Result<S::Ok, S::Error> {
        match means {
            Some(means) => s.serialize_str(&name(*means)),
            None => s.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Means>, D::Error> {
        let Some(written) = Option::<String>::deserialize(d)? else {
            return Ok(None);
        };
        Means::VARIANTS
            .iter()
            .copied()
            .find(|m| name(*m) == written)
            .map(Some)
            .ok_or_else(|| {
                let names: Vec<String> = Means::VARIANTS.iter().copied().map(name).collect();
                D::Error::custom(format!(
                    "unknown means `{written}`, expected one of {}",
                    names.join(", ")
                ))
            })
    }
}

/// One condition of a rule.
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    /// The response's status is within `[first, last]`.
    Status {
        /// The lowest status that holds.
        first: u16,
        /// The highest status that holds.
        last: u16,
    },
    /// A response header (name in lower case).
    Header {
        /// The header's name.
        name: String,
        /// The test of its value.
        test: HeaderTest,
    },
    /// A cookie the response set.
    Cookie(CookieTest),
    /// The document is HTML, as sent or as drawn.
    Document(DocumentKind),
    /// The reply is (true) or is not (false) a live page.
    Live(bool),
    /// The reply is a live page this tool runs: a browser, or a renderer.
    Runs(Runs),
    /// A test of the asked URL against the final one.
    Url(UrlTest),
    /// The final URL (after redirects) matches the pattern.
    FinalUrl {
        /// The pattern.
        matches: Pattern,
    },
    /// The asked URL matches the pattern.
    AskedUrl {
        /// The pattern.
        matches: Pattern,
    },
    /// A test of one page fact.
    Fact {
        /// The fact.
        fact: Fact,
        /// The test of its value.
        test: FactTest,
    },
    /// The document has elements the selector finds, or a selector list of `lists.yaml` by its id,
    /// counted as it streams.
    Seen {
        /// The selector, or the selector list.
        selector: Selection,
        /// Whether only the elements outside the page's frame count.
        unframed: bool,
        /// How many elements it must find; one at least when none.
        count: Option<FactTest>,
    },
    /// The document has elements the selector finds that show nothing, or a selector list of
    /// `lists.yaml` by its id.
    Empty {
        /// The selector, or the selector list.
        selector: Selection,
        /// The selector of an element each one counted must hold.
        holding: Option<String>,
        /// How many elements it must find; one at least when none.
        count: Option<FactTest>,
    },
    /// The document has elements the pattern names, counted as it streams.
    Named {
        /// The pattern.
        pattern: Pattern,
        /// How many elements it must name; one at least when none.
        count: Option<FactTest>,
    },
    /// The pattern is found somewhere in the document's bytes, read once the document is whole.
    Body {
        /// The pattern, compiled as one of bytes.
        matches: Pattern,
    },
    /// The parsed document has elements the CSS selector finds: one at least, or as many as `count`
    /// says.
    Css {
        /// The CSS selector.
        selector: String,
        /// How many elements it must find; one at least when none.
        count: Option<FactTest>,
    },
    /// The XPath expression holds of the parsed document.
    XPath(String),
    /// One of the conditions holds.
    Any(Vec<Condition>),
    /// Every one of the conditions holds.
    All(Vec<Condition>),
    /// The condition does not hold.
    Not(Box<Condition>),
}

/// A pattern a condition tests: one written in the rule, or the one `conditions.yaml` writes as one
/// string under an id, named `$<id>`: the words a rule's xpath reads by the same name, written once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Pattern {
    /// Written in the rule.
    Written(String),
    /// `conditions.yaml`'s, by its id.
    Condition(String),
}

impl From<String> for Pattern {
    fn from(written: String) -> Self {
        match written.strip_prefix('$') {
            Some(id) => Pattern::Condition(id.to_string()),
            None => Pattern::Written(written),
        }
    }
}

impl From<Pattern> for String {
    fn from(pattern: Pattern) -> Self {
        match pattern {
            Pattern::Written(written) => written,
            Pattern::Condition(id) => format!("${id}"),
        }
    }
}

/// What a `seen` or an `empty` counts: the elements a selector written there finds, or those a
/// selector list of `lists.yaml` finds (`{ list: <id> }`), the one place a part of a page is
/// written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Selection {
    /// A selector written in the rule.
    Selector(String),
    /// A selector list of `lists.yaml`.
    List(ListRef),
}

/// A selector list of `lists.yaml`, by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListRef {
    /// The list's id.
    pub list: String,
}

/// A test of a response header.
#[derive(Debug, Clone, PartialEq)]
pub enum HeaderTest {
    /// Present, with any value.
    Present,
    /// Equal, ignoring case.
    Is(String),
    /// Present with another value, ignoring case.
    Not(String),
}

/// A test of the names of the cookies the response set.
#[derive(Debug, Clone, PartialEq)]
pub enum CookieTest {
    /// A cookie of this name.
    Is(String),
    /// A cookie whose name starts with this.
    Starts(String),
}

/// A test of the asked URL against the final one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UrlTest {
    /// A deeper address ended on the same host's home page.
    SentHome,
    /// The final address is a check page by its path.
    CheckAddress,
    /// Sent off the page asked to another address that carries the way back to it in its query.
    WayBack,
}

/// A test of a fact's value, or of a count.
#[derive(Debug, Clone, PartialEq)]
pub enum FactTest {
    /// A number at least this (a list: at least this many items).
    AtLeast(u64),
    /// A number at most this (a list: at most this many items).
    AtMost(u64),
    /// A number equal to this, or a flag of this value (a list: exactly this many items).
    Is(Literal),
    /// A number at least this many percent of another fact's.
    AtLeastPercentOf(u64, Fact),
    /// A number at most this many percent of another fact's.
    AtMostPercentOf(u64, Fact),
    /// The text matches the pattern (a list: some item does).
    Matches(Pattern),
    /// Some item of the list is exactly this.
    Has(String),
}

/// A value an `is` compares with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Literal {
    /// A flag's value.
    Flag(bool),
    /// A number.
    Number(u64),
}

// ---- the written form -------------------------------------------------------

/// A condition as written: one map naming one kind of test, plus the operator of a `fact` test.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<WrittenStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    header: Option<WrittenHeader>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cookie: Option<WrittenCookie>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    document: Option<DocumentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    live: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runs: Option<Runs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<UrlTest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    final_url: Option<WrittenPattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked_url: Option<WrittenPattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fact: Option<Fact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seen: Option<Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unframed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    empty: Option<Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    holding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    named: Option<Pattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body: Option<WrittenPattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    css: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    xpath: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at_least: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at_most: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    is: Option<Literal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    matches: Option<Pattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    has: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    percent_of: Option<Fact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    any: Option<Vec<Condition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    all: Option<Vec<Condition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    not: Option<Box<Condition>>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum WrittenStatus {
    One(u16),
    Range([u16; 2]),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenHeader {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    is: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    not: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenCookie {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    is: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    starts: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenPattern {
    matches: Pattern,
}

const KINDS: &str = "status, header, cookie, document, live, runs, url, final_url, asked_url, fact, \
     seen, empty, named, body, css, xpath, any, all, not";

impl TryFrom<Written> for Condition {
    type Error = String;

    fn try_from(w: Written) -> Result<Self, String> {
        let operators = [
            w.at_least.is_some(),
            w.at_most.is_some(),
            w.is.is_some(),
            w.matches.is_some(),
            w.has.is_some(),
        ]
        .into_iter()
        .filter(|set| *set)
        .count();
        let mut found = Vec::new();
        if let Some(status) = w.status {
            found.push(match status {
                WrittenStatus::One(n) => Condition::Status { first: n, last: n },
                WrittenStatus::Range([first, last]) if first <= last => {
                    Condition::Status { first, last }
                }
                WrittenStatus::Range(_) => return Err("status range goes down".into()),
            });
        }
        if let Some(h) = w.header {
            let test = match (h.is, h.not) {
                (None, None) => HeaderTest::Present,
                (Some(v), None) => HeaderTest::Is(v),
                (None, Some(v)) => HeaderTest::Not(v),
                (Some(_), Some(_)) => return Err("header says both `is` and `not`".into()),
            };
            found.push(Condition::Header { name: h.name, test });
        }
        if let Some(c) = w.cookie {
            found.push(Condition::Cookie(match (c.is, c.starts) {
                (Some(name), None) => CookieTest::Is(name),
                (None, Some(start)) => CookieTest::Starts(start),
                _ => return Err("cookie needs exactly one of `is` and `starts`".into()),
            }));
        }
        if let Some(kind) = w.document {
            found.push(Condition::Document(kind));
        }
        if let Some(live) = w.live {
            found.push(Condition::Live(live));
        }
        if let Some(runs) = w.runs {
            found.push(Condition::Runs(runs));
        }
        if let Some(test) = w.url {
            found.push(Condition::Url(test));
        }
        if let Some(p) = w.final_url {
            found.push(Condition::FinalUrl { matches: p.matches });
        }
        if let Some(p) = w.asked_url {
            found.push(Condition::AskedUrl { matches: p.matches });
        }
        if let Some(fact) = w.fact {
            if operators != 1 {
                return Err(format!(
                    "fact `{}` needs exactly one of at_least, at_most, is, matches, has",
                    fact.as_str()
                ));
            }
            let test = if let Some(of) = w.percent_of {
                match (w.at_least, w.at_most) {
                    (Some(n), _) => FactTest::AtLeastPercentOf(n, of),
                    (_, Some(n)) => FactTest::AtMostPercentOf(n, of),
                    _ => return Err("percent_of goes with at_least or at_most".into()),
                }
            } else if let Some(n) = w.at_least {
                FactTest::AtLeast(n)
            } else if let Some(n) = w.at_most {
                FactTest::AtMost(n)
            } else if let Some(v) = w.is {
                FactTest::Is(v)
            } else if let Some(p) = w.matches {
                FactTest::Matches(p)
            } else {
                FactTest::Has(w.has.unwrap_or_default())
            };
            found.push(Condition::Fact { fact, test });
        } else if w.css.is_some() || w.seen.is_some() || w.empty.is_some() || w.named.is_some() {
            let count = match (w.at_least, w.at_most, w.is) {
                _ if w.matches.is_some() || w.has.is_some() || operators > 1 => {
                    return Err(
                        "css, seen, empty and named take at most one of at_least, at_most, \
                         is: <number>"
                            .into(),
                    );
                }
                (Some(n), ..) => Some(FactTest::AtLeast(n)),
                (_, Some(n), _) => Some(FactTest::AtMost(n)),
                (.., Some(Literal::Number(n))) => Some(FactTest::Is(Literal::Number(n))),
                (.., Some(Literal::Flag(_))) => {
                    return Err("css, seen, empty and named count elements: is: <number>".into());
                }
                (None, None, None) => None,
            };
            // Each a condition of its own: two of them written together are refused below.
            if let Some(selector) = w.css {
                let count = count.clone();
                found.push(Condition::Css { selector, count });
            }
            if (w.unframed.is_some() && w.seen.is_none())
                || (w.holding.is_some() && w.empty.is_none())
            {
                return Err("unframed goes with `seen`, holding with `empty`".into());
            }
            if let Some(selector) = w.seen {
                let (count, unframed) = (count.clone(), w.unframed == Some(true));
                found.push(Condition::Seen {
                    selector,
                    unframed,
                    count,
                });
            }
            if let Some(selector) = w.empty {
                let (count, holding) = (count.clone(), w.holding);
                found.push(Condition::Empty {
                    selector,
                    holding,
                    count,
                });
            }
            if let Some(pattern) = w.named {
                found.push(Condition::Named { pattern, count });
            }
        } else if operators > 0
            || w.percent_of.is_some()
            || w.unframed.is_some()
            || w.holding.is_some()
        {
            return Err(
                "at_least, at_most, is, matches and has go with `fact` (the counts with `css`, \
                 `seen`, `empty` and `named` too)"
                    .into(),
            );
        }
        if let Some(p) = w.body {
            found.push(Condition::Body { matches: p.matches });
        }
        if let Some(expression) = w.xpath {
            found.push(Condition::XPath(expression));
        }
        for (list, all) in [(w.any, false), (w.all, true)] {
            if let Some(list) = list {
                if list.is_empty() {
                    return Err(format!(
                        "`{}` lists nothing",
                        if all { "all" } else { "any" }
                    ));
                }
                found.push(if all {
                    Condition::All(list)
                } else {
                    Condition::Any(list)
                });
            }
        }
        if let Some(inner) = w.not {
            found.push(Condition::Not(inner));
        }
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(format!("a condition names one of: {KINDS}")),
            _ => Err(format!("a condition names only one of: {KINDS}")),
        }
    }
}

impl Written {
    /// The count of a `css`, `seen`, `empty` or `named` as written.
    fn count(&mut self, count: Option<FactTest>) {
        match count {
            Some(FactTest::AtLeast(n)) => self.at_least = Some(n),
            Some(FactTest::AtMost(n)) => self.at_most = Some(n),
            Some(FactTest::Is(v)) => self.is = Some(v),
            _ => {}
        }
    }
}

impl From<Condition> for Written {
    fn from(c: Condition) -> Self {
        let mut w = Written::default();
        match &c {
            Condition::Seen { unframed: true, .. } => w.unframed = Some(true),
            Condition::Empty { holding, .. } => w.holding.clone_from(holding),
            _ => {}
        }
        match c {
            Condition::Status { first, last } if first == last => {
                w.status = Some(WrittenStatus::One(first));
            }
            Condition::Status { first, last } => {
                w.status = Some(WrittenStatus::Range([first, last]));
            }
            Condition::Header { name, test } => {
                let (is, not) = match test {
                    HeaderTest::Present => (None, None),
                    HeaderTest::Is(v) => (Some(v), None),
                    HeaderTest::Not(v) => (None, Some(v)),
                };
                w.header = Some(WrittenHeader { name, is, not });
            }
            Condition::Cookie(test) => {
                w.cookie = Some(match test {
                    CookieTest::Is(name) => WrittenCookie {
                        is: Some(name),
                        starts: None,
                    },
                    CookieTest::Starts(start) => WrittenCookie {
                        is: None,
                        starts: Some(start),
                    },
                });
            }
            Condition::Document(kind) => w.document = Some(kind),
            Condition::Live(live) => w.live = Some(live),
            Condition::Runs(runs) => w.runs = Some(runs),
            Condition::Url(test) => w.url = Some(test),
            Condition::FinalUrl { matches } => w.final_url = Some(WrittenPattern { matches }),
            Condition::AskedUrl { matches } => w.asked_url = Some(WrittenPattern { matches }),
            Condition::Fact { fact, test } => {
                w.fact = Some(fact);
                match test {
                    FactTest::AtLeast(n) => w.at_least = Some(n),
                    FactTest::AtMost(n) => w.at_most = Some(n),
                    FactTest::AtLeastPercentOf(n, of) => {
                        (w.at_least, w.percent_of) = (Some(n), Some(of));
                    }
                    FactTest::AtMostPercentOf(n, of) => {
                        (w.at_most, w.percent_of) = (Some(n), Some(of));
                    }
                    FactTest::Is(v) => w.is = Some(v),
                    FactTest::Matches(p) => w.matches = Some(p),
                    FactTest::Has(item) => w.has = Some(item),
                }
            }
            Condition::Body { matches } => w.body = Some(WrittenPattern { matches }),
            Condition::Seen {
                selector, count, ..
            } => {
                w.seen = Some(selector);
                w.count(count);
            }
            Condition::Empty {
                selector, count, ..
            } => {
                w.empty = Some(selector);
                w.count(count);
            }
            Condition::Named { pattern, count } => {
                w.named = Some(pattern);
                w.count(count);
            }
            Condition::Css { selector, count } => {
                w.css = Some(selector);
                w.count(count);
            }
            Condition::XPath(expression) => w.xpath = Some(expression),
            Condition::Any(list) => w.any = Some(list),
            Condition::All(list) => w.all = Some(list),
            Condition::Not(inner) => w.not = Some(inner),
        }
        w
    }
}

impl Serialize for Condition {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Written::from(self.clone()).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Condition {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Condition::try_from(Written::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/seed/rule.rs"]
mod tests;
