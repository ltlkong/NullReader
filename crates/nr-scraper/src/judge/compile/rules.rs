//! Rules checked and made ready to evaluate.

use std::collections::{HashMap, HashSet};

use ::http::HeaderName;
use regex::{Regex, RegexBuilder};

use nr_shared::model::{CheckId, Means};

use crate::judge::facts::{Fact, FactKind};
use crate::judge::inspect::select::ElementSelectors;
use crate::judge::page::{Conditions, Expression, PageSet};
use crate::judge::ready::Runs;
use crate::judge::seed::Check;
use crate::judge::seed::{
    Condition, CookieTest, DocumentKind, FactTest, HeaderTest, ListRef, Literal, Of, Rule,
    Selection, UrlTest,
};

/// A compiled pattern is refused beyond this size: patterns stay small.
pub(crate) const PATTERN_SIZE_LIMIT: usize = 1 << 20;

/// A set's rules name elements by at most this many patterns (`named`), and ask for empty ones by
/// as many selectors (`empty`).
const MOST_NAMED: usize = 32;

/// The seed's checks, by id: what a rule's `check` names.
pub(crate) type Checks = HashMap<CheckId, Check>;

/// Why a rule of a set does not compile.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("rule {id:?}: {problem}")]
pub struct RuleError {
    /// The rule's id.
    pub id: String,
    /// What is wrong with it.
    pub problem: String,
}

/// A checked rule set, ordered by rule id.
#[derive(Debug, Default)]
pub(crate) struct RuleSet {
    rules: Vec<Ready>,
    /// How many tests keep a result per document (see [`Test::Fact`]).
    slots: usize,
    /// The rules that mean something, the one that decides before the others first.
    by_rank: Vec<usize>,
    /// The rules that only name their vendor, by id.
    vendor_only: Vec<usize>,
    /// The selectors the rules ask to have seen ([`Test::Seen`]), each once, as written.
    seen: Vec<(String, bool)>,
    /// The selectors the rules ask to have seen elements of that show nothing ([`Test::Empty`]),
    /// each once.
    empty: Vec<(String, Option<usize>)>,
    /// The patterns the rules ask to have seen elements named by ([`Test::Named`]), each once.
    named: Vec<Regex>,
    /// The page facts the rules test.
    facts: HashSet<Fact>,
    /// What the rules of own requests are and read ([`Ready::own`]).
    own: super::own::Own,
}

/// One rule, ready.
#[derive(Debug)]
pub(crate) struct Ready {
    pub rule: Rule,
    pub when: Vec<Test>,
    /// The rule's check as the seed declares it (`challenged`: the default one when it names none).
    pub check: Option<Check>,
    /// One of its conditions reads the parsed document (`css`, `xpath`).
    pub tree: bool,
    /// A rule of own requests (`of: own-request`), numbered among the set's.
    pub own: Option<usize>,
}

/// A condition, ready.
#[derive(Debug)]
pub(crate) enum Test {
    Status {
        first: u16,
        last: u16,
    },
    Header {
        name: HeaderName,
        test: HeaderTest,
    },
    Cookie(CookieTest),
    Document(DocumentKind),
    Live(bool),
    Runs(Runs),
    Url(UrlTest),
    FinalUrl(Regex),
    AskedUrl(Regex),
    /// `slot` numbers the test within the rule set, for a document to keep what it found.
    Fact {
        fact: Fact,
        op: Op,
        slot: usize,
    },
    /// How many elements the streaming pass saw the selector find (`index`: which of the set's
    /// selectors).
    Seen {
        index: usize,
        op: Op,
    },
    /// How many elements the selector finds the streaming pass saw show nothing.
    Empty {
        index: usize,
        op: Op,
    },
    /// How many elements the streaming pass saw the pattern name (`index`: which of the set's
    /// patterns).
    Named {
        index: usize,
        op: Op,
    },
    /// The pattern is found in the document's bytes; `slot` as for a fact.
    Body {
        pattern: regex::bytes::Regex,
        slot: usize,
    },
    /// How many elements of the parsed document the selector finds.
    Css {
        selector: String,
        op: Op,
    },
    /// The expression holds of the parsed document.
    XPath(Expression),
    Any(Vec<Test>),
    All(Vec<Test>),
    Not(Box<Test>),
}

/// The layer a test is decided at, the cheapest first.
fn layer(test: &Test) -> u8 {
    match test {
        Test::Fact { .. } | Test::Seen { .. } | Test::Empty { .. } | Test::Named { .. } => 1,
        Test::Body { .. } => 2,
        Test::Css { .. } => 3,
        Test::XPath(_) => 4,
        Test::Any(tests) | Test::All(tests) => tests.iter().map(layer).max().unwrap_or(0),
        Test::Not(inner) => layer(inner),
        _ => 0,
    }
}

/// The page facts `tests` read, at every depth.
fn facts_read(tests: &[Test], facts: &mut HashSet<Fact>) {
    for test in tests {
        match test {
            Test::Fact { fact, op, .. } => {
                facts.insert(*fact);
                if let Op::AtLeastPercentOf(_, of) | Op::AtMostPercentOf(_, of) = op {
                    facts.insert(*of);
                }
            }
            Test::Any(inner) | Test::All(inner) => facts_read(inner, facts),
            Test::Not(inner) => facts_read(std::slice::from_ref(inner), facts),
            _ => {}
        }
    }
}

/// The cheapest tests first, at every depth: a rule a cheap test fails is never asked a dearer one.
fn cheapest_first(tests: &mut [Test]) {
    for test in tests.iter_mut() {
        match test {
            Test::Any(inner) | Test::All(inner) => cheapest_first(inner),
            Test::Not(inner) => cheapest_first(std::slice::from_mut(inner)),
            _ => {}
        }
    }
    tests.sort_by_key(layer);
}

#[derive(Debug)]
pub(crate) enum Op {
    AtLeast(u64),
    AtMost(u64),
    Equals(u64),
    /// At least, at most, this many percent of another fact's number: read once both are final.
    AtLeastPercentOf(u64, Fact),
    AtMostPercentOf(u64, Fact),
    Flag(bool),
    Matches(Regex),
    /// A pattern over `source`, which is bytes.
    MatchesBytes(regex::bytes::Regex),
    Has(String),
}

impl RuleSet {
    /// Check and compile `rules`, whose checks are among `checks` and which read the named
    /// `conditions` and the selector lists `pages` holds.
    pub(crate) fn compile(
        rules: Vec<Rule>,
        checks: &Checks,
        pages: &mut PageSet,
        conditions: &Conditions,
    ) -> Result<Self, RuleError> {
        // The place of a selector among those the pass counts.
        fn seen_at(
            selectors: &mut Vec<(String, bool)>,
            selector: &str,
            unframed: bool,
        ) -> Result<usize, String> {
            let written = (selector.to_string(), unframed);
            if let Some(index) = selectors.iter().position(|known| *known == written) {
                return Ok(index);
            }
            // One of an element by itself, which the pass matches itself, or else one the tokenizer
            // reads.
            if ElementSelectors::default().add(selector)?.is_none() {
                if unframed {
                    return Err(format!(
                        "seen {selector:?}: unframed takes a selector of an element by itself"
                    ));
                }
                selector
                    .parse::<lol_html::Selector>()
                    .map_err(|e| format!("seen {selector:?}: {e}"))?;
            }
            selectors.push(written);
            Ok(selectors.len() - 1)
        }

        let mut selectors: Vec<(String, bool)> = Vec::new();
        let mut empties: Vec<(String, Option<usize>)> = Vec::new();
        let mut patterns: Vec<(String, Regex)> = Vec::new();
        let counted = |count: &Option<FactTest>| -> Result<Op, String> {
            Ok(match count {
                None => Op::AtLeast(1),
                Some(FactTest::AtLeast(n)) => Op::AtLeast(*n),
                Some(FactTest::AtMost(n)) => Op::AtMost(*n),
                Some(FactTest::Is(Literal::Number(n))) => Op::Equals(*n),
                Some(_) => return Err("elements are counted".into()),
            })
        };
        let mut tree = |condition: &Condition| -> Result<Test, String> {
            match condition {
                Condition::Seen {
                    selector,
                    unframed,
                    count,
                } => {
                    let selector = match selector {
                        Selection::Selector(selector) => selector.as_str(),
                        Selection::List(ListRef { list }) => pages.list(list).ok_or_else(|| {
                            format!("seen {{ list: {list} }}: no selector list of lists.yaml")
                        })?,
                    };
                    Ok(Test::Seen {
                        index: seen_at(&mut selectors, selector, *unframed)?,
                        op: counted(count)?,
                    })
                }
                Condition::Empty {
                    selector,
                    holding,
                    count,
                } => {
                    let holding = match holding {
                        None => None,
                        Some(held) if ElementSelectors::default().add(held)?.is_none() => {
                            return Err(format!(
                                "holding {held:?}: takes a selector of an element by itself"
                            ));
                        }
                        Some(held) => Some(seen_at(&mut selectors, held, false)?),
                    };
                    let written = (selector.clone(), holding);
                    let index = match empties.iter().position(|known| *known == written) {
                        Some(index) => index,
                        None if empties.len() == MOST_NAMED => {
                            return Err(format!(
                                "a set asks for empty elements by at most {MOST_NAMED} selectors"
                            ));
                        }
                        None => {
                            if ElementSelectors::default().add(selector)?.is_none() {
                                return Err(format!(
                                    "empty {selector:?}: takes a selector of an element by itself \
                                     (a tag, attribute tests, `:not()` of one)"
                                ));
                            }
                            empties.push(written);
                            empties.len() - 1
                        }
                    };
                    Ok(Test::Empty {
                        index,
                        op: counted(count)?,
                    })
                }
                Condition::Named {
                    pattern: written,
                    count,
                } => {
                    let index = match patterns.iter().position(|(known, _)| known == written) {
                        Some(index) => index,
                        None if patterns.len() == MOST_NAMED => {
                            return Err(format!(
                                "a set names elements by at most {MOST_NAMED} patterns"
                            ));
                        }
                        None => {
                            patterns.push((written.clone(), pattern(written)?));
                            patterns.len() - 1
                        }
                    };
                    Ok(Test::Named {
                        index,
                        op: counted(count)?,
                    })
                }
                Condition::Css { selector, count } => {
                    pages.selector(selector)?;
                    Ok(Test::Css {
                        selector: selector.clone(),
                        op: counted(count)?,
                    })
                }
                Condition::XPath(expression) => {
                    Ok(Test::XPath(pages.expression(expression, conditions)?))
                }
                _ => unreachable!("only tree conditions are compiled here"),
            }
        };
        let mut facts = HashSet::new();
        let mut slots = 0;
        let mut owns = super::own::Own::default();
        let mut ready = Vec::with_capacity(rules.len());
        for rule in rules {
            let mut when =
                ready_rule(&rule, &mut slots, &mut tree).map_err(|problem| RuleError {
                    id: rule.id.clone(),
                    problem,
                })?;
            cheapest_first(&mut when);
            facts_read(&when, &mut facts);
            let own = (rule.of == Of::OwnRequest).then(|| owns.add(&when));
            let reads_tree = own.is_none() && when.iter().any(|t| layer(t) >= 3);
            let check = check_of(&rule, checks).map_err(|problem| RuleError {
                id: rule.id.clone(),
                problem,
            })?;
            ready.push(Ready {
                rule,
                when,
                check,
                tree: reads_tree,
                own,
            });
        }
        ready.sort_by(|a, b| a.rule.id.cmp(&b.rule.id));
        let mut by_rank: Vec<usize> = (0..ready.len())
            .filter(|i| ready[*i].rule.means.is_some())
            .collect();
        by_rank.sort_by_key(|i| (ready[*i].rule.vendor.is_none(), ready[*i].rule.means));
        let vendor_only = (0..ready.len())
            .filter(|i| ready[*i].rule.means.is_none())
            .collect();
        Ok(Self {
            rules: ready,
            slots,
            by_rank,
            vendor_only,
            seen: selectors,
            empty: empties,
            named: patterns.into_iter().map(|(_, pattern)| pattern).collect(),
            facts,
            own: owns,
        })
    }

    /// What the set's rules of own requests are and read.
    pub(crate) fn own(&self) -> super::own::Own {
        self.own
    }

    pub(crate) fn seen(&self) -> &[(String, bool)] {
        &self.seen
    }

    pub(crate) fn empty(&self) -> &[(String, Option<usize>)] {
        &self.empty
    }

    pub(crate) fn named(&self) -> &[Regex] {
        &self.named
    }

    /// Whether a rule tests `fact`.
    pub(crate) fn reads(&self, fact: Fact) -> bool {
        self.facts.contains(&fact)
    }

    pub(crate) fn by_rank(&self) -> &[usize] {
        &self.by_rank
    }

    pub(crate) fn vendor_only(&self) -> &[usize] {
        &self.vendor_only
    }

    /// Whether a rule reads the parsed document.
    pub(crate) fn reads_tree(&self) -> bool {
        self.rules.iter().any(|r| r.tree)
    }

    pub(crate) fn rules(&self) -> &[Ready] {
        &self.rules
    }

    pub(crate) fn slots(&self) -> usize {
        self.slots
    }

    pub(crate) fn len(&self) -> usize {
        self.rules.len()
    }
}

/// The check `rule` names, as declared.
fn check_of(rule: &Rule, checks: &Checks) -> Result<Option<Check>, String> {
    let Some(id) = &rule.check else {
        return Ok(None);
    };
    match checks.get(id) {
        Some(check) => Ok(Some(check.clone())),
        None => Err(format!("check `{id}` is in no checks.yaml")),
    }
}

/// Check one rule alone: all but what its tree conditions write, which the whole set compiles.
///
/// # Errors
/// A message saying what is wrong, when the rule does not check.
pub fn check_rule(rule: &Rule) -> Result<(), String> {
    ready_rule(rule, &mut 0, &mut |_| Ok(Test::Live(false))).map(|_| ())
}

/// Compiles a condition the whole set compiles together (`seen`, `empty`, `named`, `css`, `xpath`).
type Tree<'a> = &'a mut dyn FnMut(&Condition) -> Result<Test, String>;

fn ready_rule(rule: &Rule, slots: &mut usize, tree: Tree<'_>) -> Result<Vec<Test>, String> {
    if rule.id.is_empty()
        || rule.id.len() > 128
        || !rule
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("an id is 1 to 128 of a-z, 0-9 and `-`".into());
    }
    if let Some(vendor) = &rule.vendor
        && (vendor.is_empty()
            || !vendor
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
    {
        return Err("a vendor is named by a-z, 0-9 and `-`".into());
    }
    if rule.vendor.is_none() && rule.means.is_none() {
        return Err("a rule names its vendor, what it means, or both".into());
    }
    if let Some(check) = &rule.check
        && !matches!(rule.means, Some(Means::Challenged | Means::Incomplete))
    {
        return Err(format!(
            "check `{check}` goes only with `challenged` or `incomplete`"
        ));
    }
    if rule.means == Some(Means::Challenged) && rule.check.is_none() {
        return Err("a `challenged` rule names its `check`".into());
    }
    if rule.when.is_empty() {
        return Err("`when` lists nothing".into());
    }
    if rule.of == Of::OwnRequest {
        super::own::check(&rule.when)?;
    }
    rule.when.iter().map(|c| ready(c, slots, tree)).collect()
}

fn ready(condition: &Condition, slots: &mut usize, tree: Tree<'_>) -> Result<Test, String> {
    Ok(match condition {
        Condition::Status { first, last } => {
            if !(100..=999).contains(first) || !(100..=999).contains(last) {
                return Err("a status is 100 to 999".into());
            }
            Test::Status {
                first: *first,
                last: *last,
            }
        }
        Condition::Header { name, test } => {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| format!("{name:?} is no header name"))?;
            Test::Header {
                name,
                test: test.clone(),
            }
        }
        Condition::Cookie(test) => {
            let name = match test {
                CookieTest::Is(n) | CookieTest::Starts(n) => n,
            };
            if name.is_empty() {
                return Err("a cookie test names a cookie".into());
            }
            Test::Cookie(test.clone())
        }
        Condition::Document(kind) => Test::Document(*kind),
        Condition::Live(live) => Test::Live(*live),
        Condition::Runs(runs) => Test::Runs(*runs),
        Condition::Url(test) => Test::Url(*test),
        Condition::FinalUrl { matches } => Test::FinalUrl(pattern(matches)?),
        Condition::AskedUrl { matches } => Test::AskedUrl(pattern(matches)?),
        Condition::Fact { fact, test } => {
            let op = fact_op(*fact, test)?;
            let slot = *slots;
            *slots += 1;
            Test::Fact {
                fact: *fact,
                op,
                slot,
            }
        }
        Condition::Body { matches } => {
            let slot = *slots;
            *slots += 1;
            Test::Body {
                pattern: body_pattern(matches)?,
                slot,
            }
        }
        Condition::Seen { .. }
        | Condition::Empty { .. }
        | Condition::Named { .. }
        | Condition::Css { .. }
        | Condition::XPath(_) => tree(condition)?,
        Condition::Any(list) => Test::Any(
            list.iter()
                .map(|c| ready(c, slots, tree))
                .collect::<Result<_, _>>()?,
        ),
        Condition::All(list) => Test::All(
            list.iter()
                .map(|c| ready(c, slots, tree))
                .collect::<Result<_, _>>()?,
        ),
        Condition::Not(inner) => Test::Not(Box::new(ready(inner, slots, tree)?)),
    })
}

fn fact_op(fact: Fact, test: &FactTest) -> Result<Op, String> {
    let kind = fact.kind();
    let op = match (kind, test) {
        (FactKind::Number | FactKind::List, FactTest::AtLeast(n)) => Op::AtLeast(*n),
        (FactKind::Number | FactKind::List, FactTest::AtMost(n)) => Op::AtMost(*n),
        (FactKind::Number | FactKind::List, FactTest::Is(Literal::Number(n))) => Op::Equals(*n),
        (
            FactKind::Number,
            FactTest::AtLeastPercentOf(n, of) | FactTest::AtMostPercentOf(n, of),
        ) => {
            if of.kind() != FactKind::Number || of.is_measured() || fact.is_measured() {
                return Err(format!(
                    "fact `{}` is a share (percent_of) of another count of the document",
                    fact.as_str()
                ));
            }
            match test {
                FactTest::AtLeastPercentOf(..) => Op::AtLeastPercentOf(*n, *of),
                _ => Op::AtMostPercentOf(*n, *of),
            }
        }
        (FactKind::Flag, FactTest::Is(Literal::Flag(v))) => Op::Flag(*v),
        (FactKind::Text, FactTest::Matches(p)) if fact == Fact::Source => {
            Op::MatchesBytes(bytes_pattern(p)?)
        }
        (FactKind::Text | FactKind::List, FactTest::Matches(p)) => Op::Matches(pattern(p)?),
        (FactKind::List, FactTest::Has(item)) => Op::Has(item.clone()),
        _ => {
            let takes = match kind {
                FactKind::Number => "at_least, at_most or is: <number>",
                FactKind::Flag => "is: true|false",
                FactKind::Text => "matches",
                FactKind::List => "matches, has, at_least, at_most or is: <number>",
            };
            return Err(format!("fact `{}` takes {takes}", fact.as_str()));
        }
    };
    Ok(op)
}

fn pattern(p: &str) -> Result<Regex, String> {
    RegexBuilder::new(p)
        .size_limit(PATTERN_SIZE_LIMIT)
        .build()
        .map_err(|e| format!("pattern {p:?}: {e}"))
}

/// A pattern over a document's text as UTF-8 bytes.
fn body_pattern(p: &str) -> Result<regex::bytes::Regex, String> {
    regex::bytes::RegexBuilder::new(p)
        .unicode(false)
        .size_limit(PATTERN_SIZE_LIMIT)
        .build()
        .map_err(|e| format!("pattern {p:?}: {e}"))
}

fn bytes_pattern(p: &str) -> Result<regex::bytes::Regex, String> {
    regex::bytes::RegexBuilder::new(p)
        .size_limit(PATTERN_SIZE_LIMIT)
        .build()
        .map_err(|e| format!("pattern {p:?}: {e}"))
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/compile/rules.rs"]
mod tests;
