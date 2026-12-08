//! Seed directories' rules checked against hand-written cases.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use strum::VariantArray as _;

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue};
use nr_shared::model::{CheckId, FailureReason, Means};
use nr_shared::time::Clock;
use serde::Deserialize;

use nr_scraper::judge::outcome::{Answer, Attempt, Replied};
use nr_scraper::judge::seed::{DocumentKind, Seeds};
use nr_scraper::judge::{
    Compiled, Frames, Judge, Judgement, Limits, Loaders, Measurements, OwnRequest, Probed, Reply,
    Runs,
};

use super::{base_dir, read_dirs};
use crate::site::PassThrough;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    html: String,
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    /// Names of the cookies the reply sets.
    #[serde(default)]
    cookies: Vec<String>,
    asked_url: String,
    final_url: String,
    /// `null`: a body that is no HTML.
    document: Option<DocumentKind>,
    /// The page's own requests its site did not serve as asked.
    #[serde(default)]
    own_requests: Vec<Own>,
    /// The tool that ran the page, a live page read once at rest; none: no live page.
    #[serde(default)]
    runs: Option<Runs>,
    /// Where the documents of the live page's frames stood, as its tool told them.
    #[serde(default)]
    frames: Vec<String>,
    /// What the browser drew of the page, read with it: a file, as `html` names its page.
    #[serde(default)]
    drawing: Option<String>,
    expect: Option<Expect>,
}

/// An own request of a case's page, as its reply was (or `reset`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Own {
    asked_url: String,
    /// Where the reply came from, when the tool followed its redirects.
    #[serde(default)]
    final_url: Option<String>,
    /// The site reset it: it has no reply.
    #[serde(default)]
    reset: bool,
    #[serde(default)]
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    /// Names of the cookies the reply sets.
    #[serde(default)]
    cookies: Vec<String>,
    #[serde(default)]
    body: String,
}

fn headers_of(headers: &BTreeMap<String, String>, cookies: &[String]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.append(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    for cookie in cookies {
        map.append(
            http::header::SET_COOKIE,
            HeaderValue::from_str(&format!("{cookie}=1; Path=/")).unwrap(),
        );
    }
    map
}

impl Own {
    fn request(&self) -> OwnRequest {
        if self.reset {
            return OwnRequest::reset(&self.asked_url);
        }
        let headers = headers_of(&self.headers, &self.cookies);
        OwnRequest::replied(
            &self.asked_url,
            self.final_url.as_deref(),
            self.status,
            &headers,
        )
        .with_body(self.body.as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    means: Means,
    rule: String,
    vendor: Option<String>,
    check: Option<CheckId>,
    #[serde(default)]
    retry_after_ms: Option<u64>,
}

impl From<Judgement> for Expect {
    fn from(j: Judgement) -> Self {
        Self {
            means: j.means,
            rule: j.rule,
            vendor: j.vendor,
            check: j.check.map(|c| c.id),
            retry_after_ms: j.retry_after_ms,
        }
    }
}

/// What `runs` measured of a case's page at rest ([`nr_scraper::judge`]'s `ready` finds it ready).
fn at_rest(judge: &Judge, runs: Runs, own: &[OwnRequest], frames: &[String]) -> Measurements {
    let activity = judge.set().activity();
    let own_data_refused = own
        .iter()
        .filter(|r| {
            r.status()
                .is_none_or(|s| activity.refused.iter().any(|range| range.contains(s)))
        })
        .count() as u64;
    let laid_out = runs == Runs::Browser;
    Measurements {
        runs: Some(runs),
        document_ms: None,
        documents: 1,
        document_loaded: true,
        navigating: false,
        requests_open: 0,
        own_data_open: 0,
        newest_request_ms: None,
        own_data_refused,
        parts_held: 0,
        since_activity_ended_ms: None,
        unread: Some(false),
        reading: Some(Probed {
            unidled_work: false,
            busy_ms: 0,
            since_work_ms: Some(60_000),
            new_content: 0,
            shown_characters: 0,
            content_characters: 0,
            loaders: if laid_out {
                Loaders::BroughtBack(0)
            } else {
                Loaders::Shown(0)
            },
            dom_growing: (runs == Runs::Renderer).then_some(false),
        }),
        frames: Frames::of(frames.iter().map(String::as_str)),
    }
}

/// The cases of a seed directory, and where their pages are.
struct Cases {
    dir: PathBuf,
    cases: Vec<Case>,
}

fn cases_of(dir: &Path) -> Cases {
    let dir = dir.to_path_buf();
    let text = std::fs::read_to_string(dir.join("cases.json"))
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    Cases {
        cases: serde_json::from_str(&text).unwrap(),
        dir,
    }
}

/// A set: the first `n` of the directories, their seeds and the cases they all hold.
struct Set {
    seeds: Seeds,
    judge: Judge,
    cases: Vec<Cases>,
}

/// Seed directories, in the order they are loaded, each with the folder of its cases.
pub type Layers = [(PathBuf, PathBuf)];

fn sets(layers: &Layers) -> Vec<Set> {
    assert_eq!(
        layers.first().map(|(seed, _)| seed),
        Some(&base_dir()),
        "the base directory comes first"
    );
    let dirs: Vec<PathBuf> = layers.iter().map(|(seed, _)| seed.clone()).collect();
    (1..=dirs.len())
        .map(|n| {
            let seeds = read_dirs(&dirs[..n]).unwrap();
            let judge = Judge::new(
                nr_shared::seed::Held::new(Compiled::compile(seeds.clone()).unwrap()),
                Limits::default(),
                Arc::new(PassThrough),
                Clock::simulated(super::JUDGED_AT_MS),
            );
            Set {
                seeds,
                judge,
                cases: layers[..n]
                    .iter()
                    .map(|(_, cases)| cases_of(cases))
                    .collect(),
            }
        })
        .collect()
}

fn judged(judge: &Judge, dir: &Path, case: &Case, chunk: usize) -> Option<Expect> {
    judgement(judge, dir, case, chunk).1.map(Expect::from)
}

/// The case's reply judged, read in chunks of `chunk`, with its headers.
fn judgement(
    judge: &Judge,
    dir: &Path,
    case: &Case,
    chunk: usize,
) -> (HeaderMap, Option<Judgement>) {
    let body = std::fs::read(dir.join(&case.html)).unwrap();
    let headers = headers_of(&case.headers, &case.cookies);
    let own: Vec<OwnRequest> = case.own_requests.iter().map(Own::request).collect();
    let mut inspector = judge.inspector(case.document, &headers);
    let mut judging = judge
        .reply(
            Reply {
                status: case.status,
                headers: &headers,
                asked_url: &case.asked_url,
                final_url: &case.final_url,
            },
            &inspector,
        )
        .own_requests(&own);
    if let Some(runs) = case.runs {
        judging = judging.measured(at_rest(judge, runs, &own, &case.frames));
    }
    if let Some(file) = &case.drawing {
        let drawing = std::fs::read(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        judging = judging
            .drawn(serde_json::from_slice(&drawing).unwrap_or_else(|e| panic!("{file}: {e}")));
    }
    let chunks: Vec<Bytes> = body.chunks(chunk).map(Bytes::copy_from_slice).collect();
    for piece in &chunks {
        inspector.feed(piece);
    }
    inspector.end();
    let judgement = super::wait(judging.conclude(&mut inspector, &chunks))
        .unwrap_or_else(|e| panic!("{}: not judged: {e}", case.html));
    (headers, judgement)
}

/// Every set of `layers` judges its cases as they expect, read whole and in small chunks.
pub fn every_set_judges_its_cases(layers: &Layers) {
    for set in sets(layers) {
        let mut wrong = Vec::new();
        let mut count = 0;
        for Cases { dir, cases } in &set.cases {
            for case in cases {
                count += 1;
                let mut expect = case.expect.clone();
                // A case that names no Retry-After takes the reply's as it is.
                let got = judged(&set.judge, dir, case, usize::MAX);
                if let (Some(e), Some(g)) = (&mut expect, &got)
                    && e.retry_after_ms.is_none()
                {
                    e.retry_after_ms = g.retry_after_ms;
                }
                if got != expect {
                    wrong.push(format!("{}: expected {expect:?}, got {got:?}", case.name));
                }
                // Read in small chunks it is judged the same.
                assert_eq!(
                    judged(&set.judge, dir, case, 7),
                    got,
                    "{} in chunks",
                    case.name
                );
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {count} cases with {} directories:\n{}",
            wrong.len(),
            set.cases.len(),
            wrong.join("\n")
        );
    }
}

/// Every vendor a set's rules name has a case, as has every `means`.
pub fn every_sets_cases_cover_every_vendor_and_every_means(layers: &Layers) {
    for set in sets(layers) {
        let cases: Vec<&Case> = set.cases.iter().flat_map(|c| &c.cases).collect();
        let judged: Vec<&Expect> = cases.iter().filter_map(|c| c.expect.as_ref()).collect();
        for vendor in set.seeds.rules.iter().filter_map(|r| r.vendor.as_deref()) {
            assert!(
                judged.iter().any(|e| e.vendor.as_deref() == Some(vendor)),
                "no case for vendor {vendor}"
            );
        }
        for &means in Means::VARIANTS {
            assert!(
                judged.iter().any(|e| e.means == means),
                "no case for {} with {} directories",
                means.as_str(),
                set.cases.len()
            );
        }
        assert!(cases.iter().any(|c| c.expect.is_none()), "no whole page");
        for case in &cases {
            if let Some(e) = &case.expect {
                assert!(
                    set.seeds.rules.iter().any(|r| r.id == e.rule),
                    "{}: no rule {}",
                    case.name,
                    e.rule
                );
            }
        }
    }
}

/// The vendors the cases in `cases` expect, each with its case's name.
pub fn vendors_expected(cases: &Path) -> Vec<(String, String)> {
    cases_of(cases)
        .cases
        .into_iter()
        .filter_map(|c| Some((c.name, c.expect?.vendor?)))
        .collect()
}

/// What each case of `layers`, judged by their set, is to a step ([`nr_scraper::judge::outcome`]).
pub fn every_case_is_delivered_or_fails_its_step_by_its_judgement(layers: &Layers) {
    let page = Attempt {
        for_page: true,
        ..Attempt::default()
    };
    let background = Attempt {
        for_page: false,
        ..page
    };
    let set = sets(layers).pop().expect("a set");
    let mut seen = Vec::new();
    let mut answered = 0;
    for Cases { dir, cases } in &set.cases {
        for case in cases {
            let (headers, judgement) = judgement(&set.judge, dir, case, usize::MAX);
            let replied = Replied {
                status: case.status,
                headers: &headers,
                judgement: judgement.as_ref(),
                blank: false,
                unshown: None,
            };
            let success = (200..300).contains(&case.status);
            let got = set.judge.outcome(replied, page);
            let expected = match &judgement {
                None => success.then_some(Answer::Page),
                Some(j) => {
                    (case.status == 404 && j.means == Means::NotFound).then_some(Answer::NotFound)
                }
            };
            assert_eq!(
                got.as_ref().ok(),
                expected.as_ref(),
                "{}: {got:?}",
                case.name
            );
            answered += usize::from(expected == Some(Answer::NotFound));
            let Some(j) = judgement.as_ref().filter(|_| success) else {
                continue;
            };
            seen.push(j.means);
            let failure = got.expect_err("a 2xx page not judged whole");
            assert!(
                failure.message.contains(&j.rule),
                "{}: {}",
                case.name,
                failure.message
            );
            // The reason each judgement fails a step for the page with, through no seed and
            // carrying no session.
            let reasons: &[FailureReason] = match j.means {
                Means::Challenged => &[FailureReason::Blocked, FailureReason::Captcha],
                // An address denied is the exit's only through a seed.
                Means::Blocked | Means::Refused | Means::AddressDenied => &[FailureReason::Blocked],
                Means::RateLimited => &[FailureReason::RateLimited],
                Means::NotFound => &[FailureReason::NoSuchPage],
                Means::SentHome | Means::Error => &[FailureReason::HttpStatus],
                Means::Incomplete => &[FailureReason::NotWhole],
            };
            assert!(
                reasons.contains(&failure.reason),
                "{}: {:?}",
                case.name,
                failure.reason
            );
            // Every judged failure carries the judgement's vendor and check.
            assert_eq!(failure.vendor, j.vendor, "{}", case.name);
            assert_eq!(
                failure.check.as_deref(),
                j.check.as_ref().map(|c| &c.id),
                "{}",
                case.name
            );
            if matches!(j.means, Means::SentHome | Means::Error | Means::Incomplete) {
                let background = set.judge.outcome(replied, background);
                assert_eq!(background, Ok(Answer::Page), "{}", case.name);
            }
        }
    }
    for means in [Means::SentHome, Means::Error, Means::Incomplete] {
        assert!(
            seen.contains(&means),
            "a 2xx case judged {}",
            means.as_str()
        );
    }
    assert!(answered > 0, "a case of the site's own 404");
}
