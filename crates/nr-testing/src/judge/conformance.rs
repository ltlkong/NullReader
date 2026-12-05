//! Conformance against a corpus of judged real pages.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue};
use nr_shared::time::Clock;
use serde::Deserialize;

use nr_scraper::judge::seed::DocumentKind;
use nr_scraper::judge::{
    Compiled, Frames, Judge, Judgement, Limits, Loaders, Measurements, OWN_REQUESTS, OwnRequest,
    Probed, Reply, Runs, outcome,
};

use super::read_dirs;
use crate::site::PassThrough;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    file: String,
    /// What the browser drew of the page, read with it.
    drawing_file: Option<String>,
    url: String,
    final_url: Option<String>,
    document: DocumentKind,
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    cookies: Vec<serde_json::Value>,
    #[serde(default)]
    own_requests: Vec<Own>,
    measurements: Option<Measured>,
    expected: Expected,
}

/// An own request as the corpus tells it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Own {
    /// `response`, `reset`, or `held` (held open, never answered).
    refusal: String,
    asked_url: String,
    final_url: Option<String>,
    #[serde(default)]
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    cookies: Vec<serde_json::Value>,
    body: Option<OwnBody>,
}

#[derive(Deserialize)]
struct OwnBody {
    bytes: String,
}

/// A live page's readings as the corpus names them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Measured {
    document_loaded: bool,
    navigating: bool,
    requests_open: u64,
    idle: bool,
    since_activity_ms: u64,
    new_content: u64,
    shown_characters: u64,
    content_characters: u64,
    loaders_brought_back: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Expected {
    means: Option<String>,
    rule: Option<String>,
    vendor: Option<String>,
    check: Option<String>,
}

/// A case judged otherwise than the corpus says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disagreement {
    /// The case's name in the corpus.
    pub case: String,
    /// What the corpus says the case is: `whole`, or the rule with its `means`, vendor and kind of
    /// check.
    pub expected: String,
    /// What the judge made of it, written the same way.
    pub got: String,
}

/// A run's result.
#[derive(Debug)]
pub struct Run {
    /// The cases judged.
    pub cases: usize,
    /// The cases judged otherwise than the corpus says.
    pub disagreements: Vec<Disagreement>,
}

impl Run {
    /// The cases judged as the corpus says.
    pub fn agreed(&self) -> usize {
        self.cases - self.disagreements.len()
    }
}

/// A listed disagreement.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    case: String,
    expected: String,
    got: String,
    #[expect(dead_code, reason = "required: no disagreement is listed without why")]
    why: String,
}

fn shown(e: &Expected) -> String {
    match &e.rule {
        None => "whole".to_string(),
        Some(rule) => {
            let mut s = format!("{rule} ({}", e.means.as_deref().unwrap_or("-"));
            if let Some(vendor) = &e.vendor {
                s.push_str(&format!(", {vendor}"));
            }
            if let Some(check) = &e.check {
                s.push_str(&format!(", {check}"));
            }
            s + ")"
        }
    }
}

/// A reply's headers, with a `set-cookie` for each cookie it set.
fn headers_of(written: &BTreeMap<String, String>, cookies: &[serde_json::Value]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in written {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.append(name, value);
        }
    }
    for cookie in cookies {
        let name = cookie
            .as_str()
            .or_else(|| cookie.get("name").and_then(|n| n.as_str()));
        if let Some(value) = name.and_then(|n| HeaderValue::from_str(&format!("{n}=1")).ok()) {
            headers.append(http::header::SET_COOKIE, value);
        }
    }
    headers
}

/// Where an own request was asked: its host and path.
fn place(url: &str) -> String {
    url::Url::parse(url).map_or_else(
        |_| url.to_string(),
        |u| format!("{}{}", u.host_str().unwrap_or(""), u.path()),
    )
}

/// The case's own requests as an engine keeps them, in the order kept, and how many of them the
/// site refused.
fn own_requests(judge: &Judge, case: &Case) -> (Vec<OwnRequest>, u64) {
    let mut kept: Vec<(String, OwnRequest)> = Vec::new();
    for own in &case.own_requests {
        let at = place(&own.asked_url);
        let request = match own.refusal.as_str() {
            "response" => {
                let redirected = own
                    .final_url
                    .as_deref()
                    .is_some_and(|from| place(from) != at);
                if own.status < 400 && !redirected {
                    // Served as asked: the place is taken back.
                    kept.retain(|(p, _)| *p != at);
                    continue;
                }
                let headers = headers_of(&own.headers, &own.cookies);
                let body = own.body.as_ref().map_or(&b""[..], |b| b.bytes.as_bytes());
                OwnRequest::replied(
                    &own.asked_url,
                    own.final_url.as_deref(),
                    own.status,
                    &headers,
                )
                .with_body(body)
            }
            "reset" => OwnRequest::reset(&own.asked_url),
            _ => continue,
        };
        let known = kept.iter().any(|(p, _)| *p == at);
        if !known && kept.len() >= OWN_REQUESTS {
            continue;
        }
        kept.retain(|(p, _)| *p != at);
        kept.push((at, request));
    }
    let rules = judge.set().activity();
    let refused = kept
        .iter()
        .filter(|(_, r)| {
            r.status()
                .is_none_or(|s| rules.refused.iter().any(|range| range.contains(s)))
        })
        .count() as u64;
    (kept.into_iter().map(|(_, r)| r).collect(), refused)
}

async fn judged(judge: &Judge, dir: &Path, case: &Case) -> Option<Judgement> {
    let body = std::fs::read(dir.join(&case.file))
        .map_or_else(|e| panic!("{}: {e}", case.file), Bytes::from);
    let headers = headers_of(&case.headers, &case.cookies);
    let (own, refused) = own_requests(judge, case);
    let mut inspector = judge.inspector(Some(case.document), &headers);
    let mut judging = judge
        .reply(
            Reply {
                status: case.status,
                headers: &headers,
                asked_url: &case.url,
                final_url: case.final_url.as_deref().unwrap_or(&case.url),
            },
            &inspector,
        )
        .own_requests(&own);
    if let Some(m) = &case.measurements {
        // The corpus records neither the document's time nor its requests' ages, so no request is
        // held by age.
        judging = judging.measured(Measurements {
            runs: Some(Runs::Browser),
            document_ms: None,
            documents: 1,
            document_loaded: m.document_loaded,
            navigating: m.navigating,
            requests_open: m.requests_open,
            own_scripts_open: 0,
            own_data_open: 0,
            newest_request_ms: None,
            own_data_refused: refused,
            parts_held: 0,
            since_activity_ended_ms: None,
            unread: Some(false),
            reading: Some(Probed {
                unidled_work: !m.idle,
                busy_ms: 0,
                since_work_ms: Some(m.since_activity_ms),
                new_content: m.new_content,
                shown_characters: m.shown_characters,
                content_characters: m.content_characters,
                loaders: Loaders::BroughtBack(m.loaders_brought_back),
                dom_growing: None,
            }),
            frames: Frames::default(),
        });
    }
    if let Some(file) = &case.drawing_file {
        let drawing = std::fs::read(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        judging = judging
            .drawn(serde_json::from_slice(&drawing).unwrap_or_else(|e| panic!("{file}: {e}")));
    }
    inspector.feed(&body);
    inspector.end();
    judging
        .conclude(&mut inspector, &[body])
        .await
        .unwrap_or_else(|e| panic!("{}: not judged: {e}", case.file))
}

/// A judgement as the corpus writes it.
fn expected(judgement: Option<Judgement>) -> Expected {
    match judgement {
        None => Expected {
            means: None,
            rule: None,
            vendor: None,
            check: None,
        },
        Some(j) => Expected {
            means: Some(j.means.as_str().to_string()),
            rule: Some(j.rule),
            vendor: j.vendor,
            check: j.check.map(|c| c.id.to_string()),
        },
    }
}

/// The judge of the set `dirs` hold, with the ids of its rules.
fn judge_of(dirs: &[PathBuf]) -> (Judge, HashSet<String>) {
    let seeds = read_dirs(dirs)
        .expect("the seed directories read")
        .expect("the seed directories hold a set")
        .seeds;
    let rules: HashSet<String> = seeds.rules.iter().map(|r| r.id.clone()).collect();
    // The corpus's documents are judged whole, whatever their length.
    let limits = Limits {
        hold_bytes: usize::MAX,
        inspect_max_bytes: usize::MAX,
    };
    let judge = Judge::new(
        Compiled::compile(seeds).expect("the seed set compiles"),
        limits,
        Arc::new(PassThrough),
        Clock::simulated(super::JUDGED_AT_MS),
    );
    (judge, rules)
}

/// The cases of the corpus in `corpus`.
fn cases_in(corpus: &Path) -> Vec<Case> {
    let text = std::fs::read_to_string(corpus.join("cases.json")).expect("the corpus's cases");
    serde_json::from_str(&text).expect("the corpus's cases read")
}

/// A page of the corpus the judge delivers, as its parser is given it.
#[derive(Debug)]
pub struct Delivered {
    /// The case's name in the corpus.
    pub name: String,
    /// Its page's file, in the corpus's folder.
    pub file: String,
    /// Its address as fetched.
    pub url: String,
    /// The charset its reply named; a drawn page's HTML is the browser's, UTF-8.
    pub charset: Option<String>,
}

/// The pages of the corpus in `corpus` the set of `dirs` delivers
/// ([`nr_scraper::judge::outcome::delivered`]), in the corpus's order.
pub fn delivered(corpus: &Path, dirs: &[PathBuf]) -> Vec<Delivered> {
    let (judge, _) = judge_of(dirs);
    cases_in(corpus)
        .into_iter()
        .filter(|case| {
            let judgement = super::wait(judged(&judge, corpus, case));
            outcome::delivered(case.status, judgement.as_ref())
        })
        .map(|case| Delivered {
            charset: match case.document {
                DocumentKind::Drawn => Some("utf-8".to_string()),
                DocumentKind::Sent => charset_named(&case.headers),
            },
            url: case.final_url.unwrap_or(case.url),
            name: case.name,
            file: case.file,
        })
        .collect()
}

/// The charset a reply's `Content-Type` names.
fn charset_named(headers: &BTreeMap<String, String>) -> Option<String> {
    let (_, value) = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))?;
    value.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        let value = value.trim().trim_matches('"').trim();
        (name.trim().eq_ignore_ascii_case("charset") && !value.is_empty())
            .then(|| value.to_string())
    })
}

/// The corpus in `corpus` judged by the set of `dirs`.
pub fn run(corpus: &Path, dirs: &[PathBuf]) -> Run {
    let (judge, rules) = judge_of(dirs);
    let cases = cases_in(corpus);
    let mut disagreements = Vec::new();
    for case in &cases {
        let got = expected(super::wait(judged(&judge, corpus, case)));
        let agrees = match &case.expected.rule {
            Some(rule) if !rules.contains(rule) => got.rule.is_some() && got.vendor.is_none(),
            _ => got == case.expected,
        };
        if !agrees {
            disagreements.push(Disagreement {
                case: case.name.clone(),
                expected: shown(&case.expected),
                got: shown(&got),
            });
        }
    }
    Run {
        cases: cases.len(),
        disagreements,
    }
}

/// [`run`], checked against the disagreements `listed` (a YAML file) accounts for.
pub fn check(corpus: &Path, dirs: &[PathBuf], listed: &Path) -> Run {
    let run = run(corpus, dirs);
    let text =
        std::fs::read_to_string(listed).unwrap_or_else(|e| panic!("{}: {e}", listed.display()));
    let listed: Vec<Listed> = serde_saphyr::from_str(&text).expect("the listed disagreements read");
    let mut problems = Vec::new();
    for d in &run.disagreements {
        let rule = |shown: &str| shown.split(' ').next().unwrap_or_default().to_string();
        match listed.iter().find(|l| l.case == d.case) {
            None => problems.push(format!(
                "not listed: {}: expected {}, got {}",
                d.case, d.expected, d.got
            )),
            Some(l) if l.expected != rule(&d.expected) || l.got != rule(&d.got) => {
                problems.push(format!(
                    "listed as {} -> {}: {}: expected {}, got {}",
                    l.expected, l.got, d.case, d.expected, d.got
                ));
            }
            Some(_) => {}
        }
    }
    for l in &listed {
        if !run.disagreements.iter().any(|d| d.case == l.case) {
            problems.push(format!("listed, but agrees now: {}", l.case));
        }
    }
    eprintln!(
        "conformance with {} seed directories: {} of {} cases agree, {} listed disagreements",
        dirs.len(),
        run.agreed(),
        run.cases,
        run.disagreements.len()
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    run
}
