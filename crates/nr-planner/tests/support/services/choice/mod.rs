pub(crate) mod sessions;

use nr_shared::learning::{self, Counter, Counts, Learned, Of, Row, Rows, State};
use nr_shared::model::Country;
use nr_shared::model::{
    CountryChoice, EngineClass, ExitPlace, Failure, FailureReason, GeoPoint, GivenUpStep, Means,
    Plan, ProxyKind, ProxyRef, ProxySeed, ScraperKind, SiteKeys, Step, StepId, StepRecord,
    TaskSpec, Timings, Verdict, WarmKey,
};
use nr_shared::producer::Assignment;
use nr_shared::proxy_pool::choice::ProxyCandidate;
use nr_shared::proxy_pool::{ProxyState, SeedUsage, SiteMarks};
use nr_shared::registry::WarmPage;
use nr_shared::tasks::TaskSnapshot;

use crate::services::choice::Kind;

/// `kind` of `class`, taking proxies and sessions, lent nothing, at the ladder's foot with a free
/// place.
pub(crate) fn kind(kind: ScraperKind, class: EngineClass) -> Kind {
    Kind {
        scraper: kind,
        class,
        accepts_proxy: true,
        accepts_session: true,
        session: None,
        warm: None,
        rung: 0,
        full: false,
    }
}

/// The warm state an instance of `kind` advertised on the test site, through `exit`, with room for
/// work.
pub(crate) fn warm(kind: &ScraperKind, exit: ProxyRef) -> WarmPage {
    WarmPage {
        scraper: kind.clone(),
        key: WarmKey {
            origin: "https://a.example".into(),
            exit: Some(exit),
        },
        instance: format!("{kind}-1"),
        free: 1,
    }
}

/// A second test light kind, `light-b`.
pub(crate) fn light_b() -> ScraperKind {
    ScraperKind::parse("light-b").unwrap()
}

/// `kinds` on the ladder in their order, the first at its foot.
pub(crate) fn ladder<const N: usize>(mut kinds: [Kind; N]) -> [Kind; N] {
    for (rung, kind) in kinds.iter_mut().enumerate() {
        kind.rung = rung;
    }
    kinds
}

/// A place as the worker's check records it: country, time zone, position.
pub(crate) fn place() -> ExitPlace {
    ExitPlace {
        country: Some(Country::from_static("CA")),
        timezone: Some("America/Vancouver".into()),
        location: Some(GeoPoint {
            latitude: 49.28,
            longitude: -123.12,
        }),
    }
}

/// The healthy seed `id` of `kind`, unused and unmarked on the site, its place known.
pub(crate) fn seed(id: &str, kind: ProxyKind) -> ProxyCandidate {
    ProxyCandidate {
        state: ProxyState {
            healthy: true,
            speed_ms: Some(100),
            exit_place: Some(place()),
            up_at_ms: Some(1),
            ..ProxyState::new(ProxySeed {
                id: id.into(),
                kind,
                url: match kind {
                    ProxyKind::Local => None,
                    ProxyKind::Isp => Some(format!("http://{id}:1")),
                    ProxyKind::Rotating => Some(format!("http://u-{{session}}:p@{id}:1")),
                },
                market: None,
                sticky_ms: (kind == ProxyKind::Rotating).then_some(600_000),
                group: None,
            })
        },
        usage: SeedUsage::default(),
        marks: SiteMarks::default(),
        pace: 1.0,
    }
}

/// A row's counts of `passed` and `refused` visitors.
pub(crate) fn judged(passed: f64, refused: f64) -> Counts {
    let mut c = Counts::default();
    c.add(Counter::Passed, passed);
    c.add(Counter::Refused, refused);
    c
}

/// A row's counts of `pages` whole pages, each ready in `ms`.
pub(crate) fn whole(pages: f64, ms: f64) -> Counts {
    let mut c = judged(pages, 0.0);
    c.add(Counter::Collected, pages);
    c.add(Counter::Whole, pages);
    c.add(Counter::WholeMs, pages * ms);
    c
}

/// `counts` with one more visitor the site turned away.
pub(crate) fn refused_once(mut counts: Counts) -> Counts {
    counts.add(Counter::Refused, 1.0);
    counts
}

/// `counts` with one more page collected not whole.
pub(crate) fn not_whole_once(mut counts: Counts) -> Counts {
    counts.add(Counter::Passed, 1.0);
    counts.add(Counter::Collected, 1.0);
    counts
}

/// A step of `kind` to `https://a.example/p`, a new visitor out directly, whose page came not
/// whole.
pub(crate) fn not_whole_step(kind: ScraperKind) -> StepRecord {
    StepRecord {
        notes: Vec::new(),
        task_id: uuid::Uuid::nil(),
        step_id: 0,
        scraper: kind,
        instance: String::new(),
        claimed_at_ms: 0,
        url: "https://a.example/p".into(),
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        proxy_id: None,
        site_token: None,
        state: nr_shared::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: Some(Verdict {
            means: Some(Means::Incomplete),
            rule: Some("page-loading".into()),
            vendor: None,
            check: None,
        }),
        page_opened: true,
        passed_check: None,
        stopped_on: None,
        failure: Some(Failure::new(
            FailureReason::NotWhole,
            "page still incomplete when its time to become ready ran out",
        )),
        late: None,
        timings: Timings {
            ttfb_ms: Some(300),
            commit_ms: Some(350),
            document_ms: Some(350),
            ready_ms: Some(20_000),
            total_ms: 20_100,
            ..Timings::default()
        },
        bytes: 50_000,
        traffic_bytes: 100_000,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        served_from: None,
    }
}

/// A step of `kind` as [`not_whole_step`], whose page came not whole otherwise.
pub(crate) fn rendered_not_whole_step(kind: ScraperKind) -> StepRecord {
    StepRecord {
        verdict: Some(Verdict {
            means: Some(Means::Incomplete),
            rule: Some("drawn-unfilled".into()),
            vendor: None,
            check: None,
        }),
        failure: Some(Failure::new(
            FailureReason::NotWhole,
            "the page's content is not all there (status 200, rule `drawn-unfilled`)",
        )),
        timings: Timings {
            ttfb_ms: Some(300),
            commit_ms: Some(350),
            document_ms: Some(350),
            ready_ms: Some(4_000),
            render_ms: Some(3_700),
            total_ms: 4_100,
            ..Timings::default()
        },
        ..not_whole_step(kind)
    }
}

/// `learned` with what `record` adds, at each level the store counts it at
/// ([`learning::levels`]), and at the vendor its page named ([`learning::at_vendor`]; no vendor an
/// earlier page named is kept here), counted today.
pub(crate) fn count(learned: &mut Learned, record: &StepRecord) {
    let counted =
        learning::counted(record, true, Some(Country::from_static("US")), None).expect("it adds");
    let add = |level: &mut Rows, rows: &[&(Row, Counts)]| {
        for (row, counts) in rows {
            level.entry(row.clone()).or_default().add_all(counts, 1.0);
        }
    };
    for (of, rows) in learning::levels(&counted) {
        let level = match of {
            Of::Site { key, .. } if counted.site.template.as_ref() == Some(&key) => {
                &mut learned.template
            }
            Of::Site { .. } => &mut learned.site,
            Of::Everywhere { .. } => &mut learned.everywhere,
            Of::Vendor(_) | Of::VendorOf(_) => unreachable!("a level is a site's or everywhere"),
        };
        add(level, &rows);
    }
    if counted.vendor.is_some() {
        add(&mut learned.vendor, &learning::at_vendor(&counted));
    }
}

/// The row of `kind` in `state`.
pub(crate) fn kind_row(kind: ScraperKind, state: State) -> Row {
    Row::Kind {
        scraper: kind,
        state,
    }
}

/// The row of `kind` through `seed`, for a new visitor or (`kept`) one carrying more.
pub(crate) fn exit_row(kind: ScraperKind, kept: bool, seed: &str) -> Row {
    Row::Exit {
        scraper: kind,
        kept,
        seed: seed.into(),
    }
}

/// The step `id` of `kind`, through the seed `exit` (none: directly).
pub(crate) fn step(id: StepId, kind: ScraperKind, exit: Option<&str>) -> Step {
    Step {
        sheets: false,
        id,
        scraper: kind,
        class: EngineClass::Light,
        late_after_ms: None,
        exit_late_after_ms: None,
        proxy: exit.map(|id| ProxyRef {
            id: id.into(),
            kind: ProxyKind::Isp,
            url: Some(format!("http://{id}:1")),
            market: None,
            sticky_ms: None,
            place: None,
            group: None,
            exit_ip: None,
            token: None,
        }),
        route: nr_shared::model::Route::New,
        capture_session: false,
        timeout_ms: 60_000,
        offered_at_ms: 0,
        work: Assignment::default(),
    }
}

/// A task to `https://a.example/p` with no deadline set.
pub(crate) fn spec() -> TaskSpec {
    TaskSpec {
        id: uuid::Uuid::nil(),
        url: Some("https://a.example/p".into()),
        original_url: Some("https://a.example/p".into()),
        origin: Some("https://a.example".into()),
        formats: Vec::new(),
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions: Vec::new(),
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: 0,
        created_at_ms: 0,
        reply_to: None,
        type_spec: nr_shared::model::TaskTypeSpec::Scrape,
        parent: None,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        max_age_ms: 0,
    }
}

/// The task as read whole: its plan `steps`, the steps of `ended` given up with their failures.
pub(crate) fn read(steps: Vec<Step>, ended: &[(StepId, Failure)]) -> TaskSnapshot {
    TaskSnapshot {
        spec: spec(),
        status: None,
        plan: Some(Plan {
            site: SiteKeys {
                origin: "https://a.example".into(),
                template: None,
            },
            steps,
            heard: Vec::new(),
            late: None,
            planned_at_ms: 0,
            notes: Vec::new(),
            site_actions: None,
        }),
        planned: 1,
        ends: 0,
        result: None,
        attempts: Vec::new(),
        given_up: ended
            .iter()
            .map(|(step_id, failure)| GivenUpStep {
                step_id: *step_id,
                failure: failure.clone(),
            })
            .collect(),
        late: None,
        winner: None,
        parses: Vec::new(),
        deadline_passed: false,
        traffic_bytes: 0,
        child_ends: Vec::new(),
        parent_state: None,
    }
}

/// A failure of `reason`, the site's doing.
pub(crate) fn failure(reason: FailureReason) -> Failure {
    Failure::new(reason, format!("{reason:?}"))
}
