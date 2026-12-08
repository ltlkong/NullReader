//! A rule's conditions evaluated over a document that may still be streaming.

use nr_shared::site::UrlCleaner;

use super::Document;
use super::address::{check_address, sent_home, way_back};
use crate::judge::compile::{Lists, Op, Ready, Test};
use crate::judge::facts::{Fact, Measured, Measurements};
use crate::judge::inspect::{Facts, Value};
use crate::judge::outcome::Unjudged;
use crate::judge::page::{Reading, Unread};
use crate::judge::ready::Loading;
use crate::judge::seed::{CookieTest, DocumentKind, HeaderTest, UrlTest};

/// Why a condition could not be answered.
#[derive(Debug)]
pub(crate) enum Unanswered {
    /// The parsed page could not be read for its expression.
    Page(Unread),
    /// The URL cleaning rules refuse an address the condition reads: why.
    Address(String),
}

impl Unanswered {
    /// What it keeps the document from, as a condition of `rule`.
    pub(super) fn of(self, rule: &str) -> Unjudged {
        match self {
            Unanswered::Page(Unread::Expression(problem)) => Unjudged::Expression {
                rule: rule.to_string(),
                problem,
            },
            Unanswered::Page(Unread::Drawing(why)) => Unjudged::Drawing(why),
            Unanswered::Address(problem) => Unjudged::Address {
                rule: rule.to_string(),
                problem,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tri {
    Holds,
    Fails,
    Open,
}

impl Tri {
    fn from(b: bool) -> Self {
        if b { Tri::Holds } else { Tri::Fails }
    }

    fn not(self) -> Self {
        match self {
            Tri::Holds => Tri::Fails,
            Tri::Fails => Tri::Holds,
            Tri::Open => Tri::Open,
        }
    }
}

/// What a document keeps of one fact test between looks.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Slot {
    /// Items of a list already matched against.
    checked: usize,
    found: bool,
    /// A final text's answer.
    answer: Option<bool>,
}

/// The reply's side of the conditions, worked out once.
#[derive(Clone)]
pub(crate) struct Replied {
    pub status: u16,
    pub headers: http::HeaderMap,
    /// Names of the cookies the response set.
    pub cookies: Vec<String>,
    pub document: Option<DocumentKind>,
    pub asked_url: String,
    pub final_url: String,
    /// Whether a deeper address was answered with the site's home page
    /// ([`super::address::sent_home`]), or why the URL cleaning rules leave it untold.
    pub sent_home: Result<bool, String>,
    pub check_address: bool,
    /// Sent off the page asked to an address that carries the way back to it
    /// ([`super::address::way_back`]).
    pub way_back: bool,
    /// What the scraper that ran the page measured of it; `None` for a reply that is no live page.
    pub measurements: Option<Measurements>,
    /// Why the live page is still loading, by those measurements ([`crate::judge::ready`]); `None`.
    pub loading: Option<Loading>,
    /// Which rules of own requests hold of the page's ([`super::own`]), by their numbers, or why
    /// one could not be answered.
    pub own: Vec<Result<bool, String>>,
}

impl Replied {
    /// A reply of `status`, `headers` and `cookies` (their names), to `asked` and served from
    /// `served`, its address facts read by the URL cleaning rules and the judge's `lists`; nothing
    /// measured of a live page yet.
    pub(crate) fn new(
        (status, headers, cookies): (u16, http::HeaderMap, Vec<String>),
        document: Option<DocumentKind>,
        (asked, served): (&str, &str),
        cleaner: &dyn UrlCleaner,
        lists: &Lists,
    ) -> Self {
        Self {
            status,
            headers,
            cookies,
            document,
            asked_url: asked.to_string(),
            final_url: served.to_string(),
            sent_home: sent_home(asked, served, cleaner),
            check_address: check_address(asked, served, lists),
            way_back: way_back(asked, served),
            measurements: None,
            loading: None,
            own: Vec::new(),
        }
    }
}

pub(crate) struct Eval<'a> {
    pub reply: &'a Replied,
    pub facts: &'a Facts,
    pub slots: &'a mut [Slot],
    /// Take every fact as final (the hold's cap was reached).
    pub forced: bool,
    /// The document as read, once it is whole (`forced`).
    pub body: Option<&'a Document>,
    /// The parsed document, once the cheaper layers could not decide; before that a tree condition
    /// is open.
    pub page: Option<&'a Reading<'a>>,
}

impl Eval<'_> {
    /// Whether `rule` holds.
    pub(crate) fn rule(&mut self, rule: &Ready) -> Result<Tri, Unjudged> {
        if let Some(n) = rule.own {
            return match self.reply.own.get(n) {
                Some(Err(problem)) => Err(Unanswered::Address(problem.clone()).of(&rule.rule.id)),
                Some(Ok(held)) => Ok(Tri::from(*held)),
                None => Ok(Tri::Fails),
            };
        }
        if rule.tree && self.reply.document.is_none() {
            return Ok(Tri::Fails);
        }
        self.all(&rule.when).map_err(|e| e.of(&rule.rule.id))
    }

    pub(crate) fn all(&mut self, tests: &[Test]) -> Result<Tri, Unanswered> {
        let mut open = false;
        for test in tests {
            match self.test(test)? {
                Tri::Fails => return Ok(Tri::Fails),
                Tri::Open => open = true,
                Tri::Holds => {}
            }
        }
        Ok(if open { Tri::Open } else { Tri::Holds })
    }

    fn any(&mut self, tests: &[Test]) -> Result<Tri, Unanswered> {
        let mut open = false;
        for test in tests {
            match self.test(test)? {
                Tri::Holds => return Ok(Tri::Holds),
                Tri::Open => open = true,
                Tri::Fails => {}
            }
        }
        Ok(if open { Tri::Open } else { Tri::Fails })
    }

    fn test(&mut self, test: &Test) -> Result<Tri, Unanswered> {
        let r = self.reply;
        Ok(match test {
            Test::Status { first, last } => Tri::from((*first..=*last).contains(&r.status)),
            Test::Header { name, test } => {
                let mut values = r
                    .headers
                    .get_all(name)
                    .iter()
                    .map(|v| String::from_utf8_lossy(v.as_bytes()).trim().to_string());
                Tri::from(match test {
                    HeaderTest::Present => r.headers.contains_key(name),
                    HeaderTest::Is(want) => values.any(|v| v.eq_ignore_ascii_case(want)),
                    HeaderTest::Not(other) => values.any(|v| !v.eq_ignore_ascii_case(other)),
                })
            }
            Test::Cookie(test) => Tri::from(r.cookies.iter().any(|name| match test {
                CookieTest::Is(want) => name == want,
                CookieTest::Starts(start) => name.starts_with(start.as_str()),
            })),
            Test::Document(kind) => Tri::from(r.document == Some(*kind)),
            Test::Live(want) => Tri::from(r.measurements.is_some() == *want),
            Test::Runs(want) => {
                Tri::from(r.measurements.as_ref().and_then(|m| m.runs) == Some(*want))
            }
            Test::Url(UrlTest::SentHome) => {
                Tri::from(r.sent_home.clone().map_err(Unanswered::Address)?)
            }
            Test::Url(UrlTest::CheckAddress) => Tri::from(r.check_address),
            Test::Url(UrlTest::WayBack) => Tri::from(r.way_back),
            Test::FinalUrl(pattern) => Tri::from(pattern.is_match(&r.final_url)),
            Test::AskedUrl(pattern) => Tri::from(pattern.is_match(&r.asked_url)),
            Test::Fact { fact, op, .. } if fact.is_measured() => {
                measured_test(r.measurements.as_ref().and_then(|m| m.value(*fact)), op)
            }
            Test::Fact {
                fact,
                op: op @ (Op::AtLeastPercentOf(percent, of) | Op::AtMostPercentOf(percent, of)),
                ..
            } => match (self.number(*fact), self.number(*of)) {
                // A share is read once both counts are final.
                ((Value::Number(n), done), (Value::Number(whole), whole_done))
                    if (done && whole_done) || self.forced =>
                {
                    let (share, bound) = (n.saturating_mul(100), percent.saturating_mul(whole));
                    Tri::from(match op {
                        Op::AtLeastPercentOf(..) => share >= bound,
                        _ => share <= bound,
                    })
                }
                ((Value::Number(_), _), (Value::Number(_), _)) => Tri::Open,
                _ => Tri::Fails,
            },
            // Dear to read (the page's JSON-LD against its shown text): once, when the document is
            // whole.
            Test::Fact {
                fact: fact @ (Fact::ListedUnshown | Fact::ListedShown),
                op,
                ..
            } => match self.number(*fact) {
                (Value::Number(n), true) => count(n, true, op),
                _ => Tri::Open,
            },
            Test::Fact { fact, op, slot } => {
                let (value, done) = self.facts.value(*fact);
                fact_test(value, done || self.forced, done, op, &mut self.slots[*slot])
            }
            Test::Seen { index, op } => count(
                self.facts.seen.get(*index).copied().unwrap_or(0),
                self.facts.ended || self.forced,
                op,
            ),
            Test::Empty { index, op } => count(
                self.facts.empty.get(*index).copied().unwrap_or(0),
                self.facts.ended || self.forced,
                op,
            ),
            Test::Named { index, op } => count(
                self.facts.named.get(*index).copied().unwrap_or(0),
                self.facts.ended || self.forced,
                op,
            ),
            Test::Body { pattern, slot } => {
                let (forced, body) = (self.forced, self.body);
                text_test(forced, forced, &mut self.slots[*slot], || {
                    body.is_some_and(|document| pattern.is_match(document.utf8()))
                })
            }
            Test::Css { selector, op } => match self.page {
                Some(page) => count(page.count(selector), true, op),
                None => Tri::Open,
            },
            Test::XPath(expression) => match self.page {
                Some(page) => Tri::from(page.holds(expression, r).map_err(Unanswered::Page)?),
                None => Tri::Open,
            },
            Test::Any(tests) => self.any(tests)?,
            Test::All(tests) => self.all(tests)?,
            Test::Not(inner) => self.test(inner)?.not(),
        })
    }
}

impl Eval<'_> {
    /// A fact's value and whether it is final.
    fn number(&self, fact: Fact) -> (Value<'_>, bool) {
        match fact {
            Fact::ListedUnshown | Fact::ListedShown if self.facts.ended || self.forced => {
                let (unshown, shown) = self.facts.listed();
                let n = if fact == Fact::ListedUnshown {
                    unshown
                } else {
                    shown
                };
                (Value::Number(n), true)
            }
            _ => self.facts.value(fact),
        }
    }
}

/// A measured fact is final as measured; one the page has no value of fails every test.
fn measured_test(value: Option<Measured<'_>>, op: &Op) -> Tri {
    match value {
        Some(Measured::Number(n)) => count(n, true, op),
        Some(Measured::List(items)) => match op {
            Op::Matches(pattern) => Tri::from(items.iter().any(|item| pattern.is_match(item))),
            Op::Has(want) => Tri::from(items.contains(want)),
            _ => count(items.len() as u64, true, op),
        },
        None => Tri::Fails,
    }
}

fn count(n: u64, done: bool, op: &Op) -> Tri {
    match op {
        Op::AtLeast(least) if n >= *least => Tri::Holds,
        Op::AtMost(most) | Op::Equals(most) if n > *most => Tri::Fails,
        _ if !done => Tri::Open,
        Op::AtLeast(_) => Tri::Fails,
        Op::AtMost(_) => Tri::Holds,
        Op::Equals(want) => Tri::from(n == *want),
        _ => Tri::Fails,
    }
}

/// `done`: take the value as final; `really`: it is.
fn fact_test(value: Value<'_>, done: bool, really: bool, op: &Op, slot: &mut Slot) -> Tri {
    match value {
        Value::Number(n) => count(n, done, op),
        Value::Flag(set) => match op {
            Op::Flag(want) if set => Tri::from(*want),
            Op::Flag(want) if done => Tri::from(!*want),
            _ => Tri::Open,
        },
        Value::Text(text) => text_test(done, really, slot, || match op {
            Op::Matches(pattern) => pattern.is_match(text),
            _ => false,
        }),
        Value::Bytes(bytes) => text_test(done, really, slot, || match op {
            Op::MatchesBytes(pattern) => pattern.is_match(bytes),
            _ => false,
        }),
        Value::List(items) => match op {
            Op::Matches(_) | Op::Has(_) => {
                if !slot.found {
                    for item in &items[slot.checked.min(items.len())..] {
                        slot.found = match op {
                            Op::Matches(pattern) => pattern.is_match(item),
                            Op::Has(want) => item == want,
                            _ => false,
                        };
                        if slot.found {
                            break;
                        }
                    }
                    slot.checked = items.len();
                }
                if slot.found {
                    Tri::Holds
                } else if done {
                    Tri::Fails
                } else {
                    Tri::Open
                }
            }
            _ => count(items.len() as u64, done, op),
        },
    }
}

fn text_test(done: bool, really: bool, slot: &mut Slot, matches: impl FnOnce() -> bool) -> Tri {
    if let Some(answer) = slot.answer {
        return Tri::from(answer);
    }
    if !done {
        return Tri::Open;
    }
    let answer = matches();
    if really {
        slot.answer = Some(answer);
    }
    Tri::from(answer)
}
