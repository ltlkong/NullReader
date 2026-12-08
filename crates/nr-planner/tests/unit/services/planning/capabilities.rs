use nr_shared::model::Country;
use nr_shared::model::{Action, ContentKind, CountryChoice, FormatSpec, TaskSpec};
use nr_shared::producer::Declaration;
use nr_shared::registry::RegisteredParser;
use strum::VariantArray as _;
use uuid::Uuid;

use super::*;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

/// A kind, its class, its features and the verbs it runs.
type Registered<'a> = (ScraperKind, EngineClass, &'a [Feature], &'a [Verb]);

/// Made-up formats: the scrapers' document, what a parser makes of it, and an image only a heavy
/// scraper makes.
const DOC: FormatSpec = FormatSpec::new("doc-a", "html", "text/html", true);
const TEXT_A: FormatSpec = FormatSpec::new("text-a", "txt", "text/plain", true);
const TEXT_B: FormatSpec = FormatSpec::new("text-b", "txt", "text/plain", true);
const PICTURE: FormatSpec = FormatSpec::new("picture-a", "png", "image/png", false);

fn snap(kinds: &[Registered<'_>], parsers: &[FormatSpec]) -> Snapshot {
    let mut s = Snapshot::default();
    for (kind, class, accepts, verbs) in kinds {
        s.scrapers.insert(
            kind.clone(),
            Declaration::scraper(
                *class,
                accepts.to_vec(),
                vec![nr_testing::formats::PAGE],
                vec![DOC],
            )
            .acting(verbs),
        );
    }
    if !parsers.is_empty() {
        parser(&mut s, "p", nr_testing::formats::PAGE, parsers);
    }
    s
}

fn parser(s: &mut Snapshot, name: &str, kind: ContentKind, outputs: &[FormatSpec]) {
    s.parsers.insert(
        name.into(),
        RegisteredParser {
            declaration: Declaration::parser([(kind, outputs.to_vec())]),
        },
    );
}

fn spec(actions: bool) -> TaskSpec {
    acting(if actions {
        vec![Action::Scroll { screens: None }]
    } else {
        vec![]
    })
}

fn acting(actions: Vec<Action>) -> TaskSpec {
    TaskSpec {
        id: Uuid::nil(),
        url: Some("https://a.example/".into()),
        original_url: Some("https://a.example/".into()),
        origin: Some("https://a.example".into()),
        formats: vec![TEXT_A.format],
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions,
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

fn both() -> [Registered<'static>; 2] {
    [
        (
            light_a(),
            EngineClass::Light,
            &[Feature::Proxy, Feature::Session],
            &[Verb::Wait],
        ),
        (
            heavy_a(),
            EngineClass::Heavy,
            &[Feature::Render],
            Verb::VARIANTS,
        ),
    ]
}

fn kinds(found: Result<Vec<Serving>, Failure>) -> Vec<ScraperKind> {
    found.unwrap().into_iter().map(|s| s.scraper).collect()
}

/// light-a, heavy-a and heavy-b, in that order.
fn on_ladder() -> Ladder {
    Ladder(vec![light_a(), heavy_a(), heavy_b()])
}

fn plain(s: &Snapshot, spec: &TaskSpec) -> Result<Vec<Serving>, Failure> {
    through(s, spec, &on_ladder(), Exits::Any)
}

fn through(
    s: &Snapshot,
    spec: &TaskSpec,
    ladder: &Ladder,
    exits: Exits,
) -> Result<Vec<Serving>, Failure> {
    candidates(
        s,
        &spec.formats,
        &spec.actions,
        Rungs::Ladder(ladder),
        exits,
    )
}

#[test]
fn the_listed_kinds_of_both_classes_serve_a_plain_task_each_at_its_place() {
    let s = snap(&both(), &[TEXT_A]);
    assert_eq!(
        plain(&s, &spec(false)).unwrap(),
        vec![
            Serving {
                scraper: light_a(),
                class: EngineClass::Light,
                rung: 0
            },
            Serving {
                scraper: heavy_a(),
                class: EngineClass::Heavy,
                rung: 1
            }
        ]
    );
}

/// A kind nothing in the planner has heard of is planned as soon as it registers and the ladder
/// lists it, at its place.
#[test]
fn a_new_kind_is_planned_and_ordered_by_the_ladder_and_one_not_listed_serves_nothing() {
    let newcomer = ScraperKind::parse("heavy-zz").unwrap();
    let mut registered = both().to_vec();
    registered.push((newcomer.clone(), EngineClass::Heavy, &[], Verb::VARIANTS));
    let s = snap(&registered, &[TEXT_A]);
    let task = spec(false);
    assert_eq!(
        kinds(plain(&s, &task)),
        vec![light_a(), heavy_a()],
        "heavy-zz is not listed"
    );
    let ordered = Ladder(vec![newcomer.clone(), heavy_b(), heavy_a()]);
    assert_eq!(
        kinds(through(&s, &task, &ordered, Exits::Any)),
        vec![newcomer, heavy_a()],
        "heavy-b is not registered: skipped; light-a is not listed"
    );
    assert!(!s.scrapers.contains_key(&heavy_b()));
    let err = through(&s, &task, &Ladder::default(), Exits::Any).unwrap_err();
    assert!(
        err.message.contains("planner.ladder: []"),
        "an empty ladder serves nothing: {}",
        err.message
    );
}

#[test]
fn actions_go_to_the_kinds_that_run_their_verbs() {
    let s = snap(&both(), &[TEXT_A]);
    assert_eq!(kinds(plain(&s, &spec(true))), vec![heavy_a()]);
    // A verb the light kind runs: light is planned too, not only the browser.
    let wait = acting(vec![Action::Wait { ms: 0 }]);
    assert_eq!(kinds(plain(&s, &wait)), vec![light_a(), heavy_a()]);
    let s = snap(&both()[..1], &[TEXT_A]);
    let err = plain(&s, &spec(true)).unwrap_err();
    assert!(err.message.contains("actions: scroll"), "{}", err.message);
}

#[test]
fn a_format_light_cannot_produce_restricts_to_heavy() {
    let mut s = snap(&both(), &[TEXT_A]);
    s.scrapers
        .get_mut(&heavy_a())
        .unwrap()
        .outputs
        .push(PICTURE);
    let mut shot = spec(false);
    shot.formats = vec![PICTURE.format];
    assert_eq!(kinds(plain(&s, &shot)), vec![heavy_a()]);
}

/// A made-up parser that reads text out of a kind only the browser may output.
#[test]
fn a_parser_serves_the_kinds_that_may_output_what_it_accepts() {
    use nr_shared::producer::Accepts;
    let mut s = snap(&both(), &[]);
    if let Accepts::Step { kinds, .. } = &mut s.scrapers.get_mut(&heavy_a()).unwrap().accepts {
        kinds.push(nr_testing::formats::SHEET);
    }
    parser(&mut s, "ocr", nr_testing::formats::SHEET, &[TEXT_B]);
    let mut text = spec(false);
    text.formats = vec![TEXT_B.format];
    assert_eq!(kinds(plain(&s, &text)), vec![heavy_a()]);
    let err = plain(&s, &spec(false)).unwrap_err();
    assert!(err.message.contains("text-a"), "{}", err.message);
    // The reply as it came needs no parser at all.
    text.formats = vec![DOC.format];
    assert_eq!(kinds(plain(&s, &text)), vec![light_a(), heavy_a()]);
}

/// A made-up parser that makes text-b of a page and of a PDF, and text-a of a page alone: where
/// every scraper's reply is a PDF, text-b is served and text-a is refused, each output by the kinds
/// it is made of.
#[test]
fn a_format_is_served_only_where_it_is_made_of_a_kind_a_scraper_outputs() {
    use nr_shared::producer::Accepts;
    const PDF: ContentKind = ContentKind::from_static("pdf");
    let mut s = snap(&both(), &[]);
    for declaration in s.scrapers.values_mut() {
        if let Accepts::Step { kinds, .. } = &mut declaration.accepts {
            *kinds = vec![PDF];
        }
    }
    s.parsers.insert(
        "p".into(),
        RegisteredParser {
            declaration: Declaration::parser([
                (nr_testing::formats::PAGE, vec![TEXT_A, TEXT_B]),
                (PDF, vec![TEXT_B]),
            ]),
        },
    );
    let mut asked = spec(false);
    asked.formats = vec![TEXT_B.format];
    assert_eq!(kinds(plain(&s, &asked)), vec![light_a(), heavy_a()]);
    asked.formats = vec![TEXT_A.format];
    let err = plain(&s, &asked).unwrap_err();
    assert!(err.message.contains("text-a"), "{}", err.message);
}

#[test]
fn only_registered_engines_are_candidates() {
    let s = snap(&both()[..1], &[TEXT_A]);
    assert_eq!(kinds(plain(&s, &spec(false))), vec![light_a()]);
    let s = snap(&both()[1..], &[TEXT_A]);
    assert_eq!(kinds(plain(&s, &spec(false))), vec![heavy_a()]);
}

#[test]
fn nothing_live_is_a_clear_failure() {
    let err = plain(&Snapshot::default(), &spec(false)).unwrap_err();
    assert_eq!(err.reason, FailureReason::Unavailable);
    assert!(err.message.contains("no live scraper"), "{}", err.message);
    // Scrapers alive but no parser for text-a.
    let err = plain(&snap(&both(), &[]), &spec(false)).unwrap_err();
    assert!(err.message.contains("text-a"), "{}", err.message);
}

/// A sitemap file whose kind (`planner.files_kind`) is not running fails naming that key and its
/// kind, not the ladder.
#[test]
fn a_file_kind_not_live_is_named_by_its_own_key() {
    let s = snap(&both(), &[TEXT_A]);
    let task = spec(false);
    let files = Ladder(vec![heavy_b()]);
    let err = candidates(&s, &task.formats, &[], Rungs::FileKind(&files), Exits::Any).unwrap_err();
    assert_eq!(err.reason, FailureReason::Unavailable);
    assert_eq!(
        err.message,
        format!(
            "planner.files_kind, {}, is not live or cannot serve this task (formats: text-a); \
             live scrapers: [{}]",
            heavy_b(),
            [heavy_a(), light_a()]
                .map(|kind| kind.to_string())
                .join(", ")
        )
    );
    // Live, it serves the task alone.
    let files = Ladder(vec![heavy_a()]);
    assert_eq!(
        kinds(candidates(
            &s,
            &task.formats,
            &[],
            Rungs::FileKind(&files),
            Exits::Any
        )),
        vec![heavy_a()]
    );
}

/// A site that may only be reached through proxy seeds is served by the kinds that route through a
/// proxy, and by no other.
#[test]
fn only_proxy_routing_engines_serve_a_site_that_may_not_go_direct() {
    let s = snap(&both(), &[TEXT_A]);
    let task = spec(false);
    for exits in [Exits::Any, Exits::Direct] {
        assert_eq!(
            kinds(through(&s, &task, &on_ladder(), exits)),
            vec![light_a(), heavy_a()]
        );
    }
    assert_eq!(
        kinds(through(&s, &task, &on_ladder(), Exits::Proxies)),
        vec![light_a()]
    );
    let failure = through(&s, &spec(true), &on_ladder(), Exits::Proxies).unwrap_err();
    assert!(failure.message.contains("proxies.use_local is false"));
    // No live scraper can serve it: unavailable, as every other such end, not the engine's fault.
    assert_eq!(failure.reason, FailureReason::Unavailable);
    // The listed heavy kind cannot route through a proxy.
    let mut registered = both().to_vec();
    registered.push((heavy_b(), EngineClass::Heavy, &[Feature::Proxy], &[]));
    let s = snap(&registered, &[TEXT_A]);
    let listed = Ladder(vec![light_a(), heavy_a()]);
    assert_eq!(
        kinds(through(&s, &task, &listed, Exits::Proxies)),
        vec![light_a()]
    );
}

/// The file kind serves a child asking the sitemap reading's format alone.
#[test]
fn the_file_kind_serves_a_parents_files_alone() {
    use crate::services::planning::FileKind;
    let files = FileKind::new(TEXT_A.format, heavy_b());
    let ladder = Ladder(vec![light_a(), heavy_a()]);
    let file = [TEXT_A.format];
    assert!(matches!(
        files.rungs(true, &file, &ladder),
        Rungs::FileKind(Ladder(kinds)) if kinds == &[heavy_b()]
    ));
    assert!(matches!(
        files.rungs(false, &file, &ladder),
        Rungs::Ladder(listed) if listed == &ladder
    ));
    let more = [TEXT_A.format, DOC.format];
    assert!(matches!(
        files.rungs(true, &more, &ladder),
        Rungs::Ladder(listed) if listed == &ladder
    ));
}
