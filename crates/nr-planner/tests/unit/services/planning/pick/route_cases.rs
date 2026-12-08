//! The ideal learning routes, checked on simulated sites.

use nr_shared::learning::{Counter, Row, State};
use nr_shared::model::{Ended, FailureReason, ScraperKind};
use nr_testing::formats::{DOC, PICTURE};

use crate::services::choice::course::{self, Course};
use crate::services::choice::sample::{judged, whole};
use crate::services::planning::route_sim::{
    Answer, LearnedBefore, Sim, SimLadder, Site, TaskRun, Visit, h1, h2, l1, l2,
};

/// The site the cases ask for.
const SITE: &str = "https://a.example";
/// The site of a task that holds a kind's places.
const ELSEWHERE: &str = "https://b.example";
/// What goes by between two tasks on the site: long enough for every warm state to be gone.
const BETWEEN_MS: u64 = 10 * 60_000;

fn light(kind: &ScraperKind) -> bool {
    kind.as_str().starts_with("light")
}

/// Say the runs of a case.
fn say(case: &str, runs: &[&TaskRun]) {
    for run in runs {
        println!("{}", run.said(case));
    }
}

/// Each run ran one route at a time (but a late route beside one).
fn one_at_a_time(runs: &[&TaskRun]) {
    for run in runs {
        assert!(run.one_at_a_time(), "{:?}", run.routes());
    }
}

/// Case 4's site: new and warm visitors of L1, L2 and H1 refused.
fn only_h2_passes(h1_passes: bool) -> Site {
    Box::new(move |v: &Visit<'_>| {
        if *v.scraper == h2() || (v.state == State::Session && light(v.scraper)) {
            return Answer::whole(v.scraper);
        }
        if h1_passes && *v.scraper == h1() {
            return Answer::whole(v.scraper);
        }
        Answer::refused(v.scraper)
    })
}

async fn case_1_every_kind_gets_the_page_whole(before: LearnedBefore) {
    let mut sim = Sim::new(
        SimLadder::Four,
        before,
        Box::new(|v| Answer::whole(v.scraper)),
    )
    .await;
    let t1 = sim.task(SITE, &[DOC]).await;
    sim.idle(1_000).await;
    let t2 = sim.task(SITE, &[DOC]).await;
    sim.idle(BETWEEN_MS).await;
    let t3 = sim.task(SITE, &[DOC]).await;
    say(&format!("case 1, {before}"), &[&t1, &t2, &t3]);

    assert_eq!(t1.routes(), ["light-a new whole"]);
    assert_eq!(t2.routes(), ["light-a warm whole"]);
    assert_eq!(t3.routes(), ["light-a new whole"]);
    one_at_a_time(&[&t1, &t2, &t3]);
}

async fn case_2_l1_not_whole_the_rest_whole(before: LearnedBefore) {
    let site: Site = Box::new(|v| {
        if *v.scraper == l1() {
            Answer::not_whole(v.scraper)
        } else {
            Answer::whole(v.scraper)
        }
    });
    let mut sim = Sim::new(SimLadder::Four, before, site).await;
    let t1 = sim.task(SITE, &[DOC]).await;
    sim.idle(BETWEEN_MS).await;
    let t2 = sim.task(SITE, &[DOC]).await;
    say(&format!("case 2, {before}"), &[&t1, &t2]);

    assert_eq!(t1.routes(), ["light-a new not whole", "light-b new whole"]);
    assert_eq!(t2.routes(), ["light-b new whole"]);
    one_at_a_time(&[&t1, &t2]);
}

async fn case_3_both_light_kinds_not_whole_both_browsers_whole(before: LearnedBefore) {
    let site: Site = Box::new(|v| {
        if light(v.scraper) {
            Answer::not_whole(v.scraper)
        } else {
            Answer::whole(v.scraper)
        }
    });
    let mut sim = Sim::new(SimLadder::Four, before, site).await;
    let t1 = sim.task(SITE, &[DOC]).await;
    say(&format!("case 3, {before}"), &[&t1]);

    assert_eq!(
        t1.routes(),
        [
            "light-a new not whole",
            "light-b new not whole",
            "heavy-a new whole"
        ]
    );
    one_at_a_time(&[&t1]);
}

/// A later task carries the session H2 captured.
///
/// On the market, the session is expected sooner than every light kind's new visitor: T2 carries
/// it. With nothing learned anywhere, light-b was never tried on the site, but a new visitor must
/// pass its seed's door as well as the site's check, and a session passed the door when it was
/// earned: light-b's chance, its door's (which let H2 in) times its even odds, is below the
/// session's even odds, so T2 carries the session too (2026-12-08: a door is a gate). T3 carries
/// the session (2026-12-07: on a site seen, the tier parts only routes the learned rows
/// leave level).
async fn case_4_only_h2_and_its_session_pass(before: LearnedBefore) {
    let mut sim = Sim::new(SimLadder::Four, before, only_h2_passes(false)).await;
    let t1 = sim.task(SITE, &[DOC]).await;
    let captured = sim.sessions(SITE).await;
    sim.idle(BETWEEN_MS).await;
    let t2 = sim.task(SITE, &[DOC]).await;
    sim.idle(BETWEEN_MS).await;
    let t3 = sim.task(SITE, &[DOC]).await;
    say(&format!("case 4, {before}"), &[&t1, &t2, &t3]);
    println!("case 4, {before}: sessions after T1: {captured:?}\n");

    assert_eq!(t1.routes(), ["light-a new refused", "heavy-b new whole"]);
    assert_eq!(captured, ["s/heavy-b/1"]);
    assert_eq!(t2.routes(), ["light-a session(s/heavy-b/1) whole"]);
    assert_eq!(t3.routes(), ["light-a session(s/heavy-b/1) whole"]);
    one_at_a_time(&[&t1, &t2, &t3]);
}

/// A later task carries the session H1 captured, L1 carrying it, as in case 4, whatever was learned
/// before.
async fn case_5_h1_passes_too_and_h2_has_no_free_place(before: LearnedBefore) {
    let mut sim = Sim::new(SimLadder::Four, before, only_h2_passes(true)).await;
    sim.places(&h2(), 1);
    sim.hold_places(&h2(), ELSEWHERE, 30_000).await;
    let t1 = sim.task(SITE, &[DOC]).await;
    sim.idle(BETWEEN_MS).await;
    let t2 = sim.task(SITE, &[DOC]).await;
    sim.idle(BETWEEN_MS).await;
    let t3 = sim.task(SITE, &[DOC]).await;
    say(&format!("case 5, {before}"), &[&t1, &t2, &t3]);

    assert_eq!(t1.routes(), ["light-a new refused", "heavy-a new whole"]);
    assert_eq!(t2.routes(), ["light-a session(s/heavy-a/1) whole"]);
    assert_eq!(t3.routes(), ["light-a session(s/heavy-a/1) whole"]);
    one_at_a_time(&[&t1, &t2, &t3]);
}

async fn case_5b_h1_refused_and_h2_has_no_free_place(before: LearnedBefore) {
    let mut sim = Sim::new(SimLadder::Four, before, only_h2_passes(false)).await;
    sim.places(&h2(), 1);
    sim.hold_places(&h2(), ELSEWHERE, 30_000).await;
    let t1 = sim.task(SITE, &[DOC]).await;
    say(&format!("case 5b, {before}"), &[&t1]);

    assert_eq!(
        t1.routes(),
        [
            "light-a new refused",
            "heavy-a new refused",
            "heavy-b new whole"
        ]
    );
    // H2's route waited for its place.
    let h2_route = &t1.routes[2];
    assert!(h2_route.taken_ms.unwrap() > h2_route.set_ms, "{h2_route:?}");
    one_at_a_time(&[&t1]);
}

/// Case 6's site: session `s/a` refused, every other visitor let in.
fn refuses_s_a() -> Site {
    Box::new(|v| match v.session {
        Some("s/a") => Answer::refused(v.scraper),
        _ => Answer::whole(v.scraper),
    })
}

/// The sessions were captured by H2 and never got a user a page.
async fn case_6_one_of_two_sessions_refused(before: LearnedBefore) {
    let mut sim = Sim::new(SimLadder::Four, before, refuses_s_a()).await;
    sim.session(SITE, "s/a", &h2(), false).await;
    sim.session(SITE, "s/b", &h2(), false).await;
    let t = sim.task(SITE, &[DOC]).await;
    say(&format!("case 6, {before}"), &[&t]);

    // What the task's ends counted (`course`), and what the learned rows hold of L1 carrying a
    // session on the site.
    let snapshot = sim.snapshot(t.id).await;
    let ended = course::ended(&snapshot);
    let course = Course::of(&ended, 2);
    let learned = sim.learned(SITE).await;
    let row = Row::Kind {
        scraper: l1(),
        state: State::Session,
    };
    let refused = learned.site.get(&row).map(|c| c.get(Counter::Refused));
    println!(
        "case 6, {before}: refusals the task counted: {:?}; the learned rows' refusals of light-a (session) on the site: {refused:?}; sessions left: {:?}\n",
        course.refusals,
        sim.sessions(SITE).await,
    );

    // After `s/a`, the least expected time decides between light-b carrying `s/b` and light-a's
    // new visitor (2026-12-07). A new visitor must pass a door the site never showed, at
    // even odds, as well as the site's check (2026-12-08: a door is a gate): on the market, 500 ms
    // at a chance of 0.20, against the session's 600 ms at 0.50, so the session is expected
    // sooner; with nothing learned, no time is known and the session's chance is the better.
    assert_eq!(
        t.routes(),
        ["light-a session(s/a) refused", "light-b session(s/b) whole"]
    );
    assert!(course.refusals.is_empty(), "{:?}", course.refusals);
    one_at_a_time(&[&t]);
}

/// Case 6 with sessions that got users pages before.
async fn case_6_with_sessions_that_got_pages_before(before: LearnedBefore) {
    let mut sim = Sim::new(SimLadder::Four, before, refuses_s_a()).await;
    sim.session(SITE, "s/a", &h2(), true).await;
    sim.session(SITE, "s/b", &h2(), true).await;
    let t = sim.task(SITE, &[DOC]).await;
    say(&format!("case 6, sessions proven, {before}"), &[&t]);

    assert_eq!(
        t.routes(),
        ["light-a session(s/a) refused", "light-a session(s/b) whole"]
    );
    one_at_a_time(&[&t]);
}

/// Shows the routes after the sessions. After `s/a`, the least expected time decides between
/// `s/b` and light-a's new visitor, as in case 6: `s/b` first.
async fn case_7_both_sessions_and_light_new_visitors_refused(before: LearnedBefore) {
    let site: Site = Box::new(|v| {
        if v.session.is_some() || *v.scraper != h2() {
            Answer::refused(v.scraper)
        } else {
            Answer::whole(v.scraper)
        }
    });
    let mut sim = Sim::new(SimLadder::Four, before, site).await;
    sim.session(SITE, "s/a", &h2(), false).await;
    sim.session(SITE, "s/b", &h2(), false).await;
    let t = sim.task(SITE, &[DOC]).await;
    say(&format!("case 7, {before}"), &[&t]);

    assert_eq!(
        t.routes()[..2],
        [
            "light-a session(s/a) refused",
            "light-b session(s/b) refused"
        ]
    );
    assert!(t.status.is_some(), "the task ends");
    one_at_a_time(&[&t]);
}

/// The exits a run's routes went out through, in order.
fn exits(run: &TaskRun) -> Vec<&str> {
    run.routes
        .iter()
        .map(|r| r.exit.as_deref().unwrap_or("direct"))
        .collect()
}

/// A site that refuses every new visitor of the ladder.
async fn every_new_visitor_refused(
    ladder: SimLadder,
    before: LearnedBefore,
    case: &str,
) -> TaskRun {
    let mut sim = Sim::new(ladder, before, Box::new(|v| Answer::refused(v.scraper))).await;
    let t = sim.task(SITE, &[DOC]).await;
    say(&format!("{case}, {before}"), &[&t]);
    one_at_a_time(&[&t]);
    t
}

/// What the task of a site that refuses every new visitor fails with.
fn refused_through_every_exit(run: &TaskRun, top: &ScraperKind) {
    assert_eq!(run.status, Some(Ended::Failed));
    let error = run.error.as_deref().unwrap_or_default();
    let expected = format!(
        "no route is left: the site refused {top}, the highest kind on the ladder serving the \
         request, through every exit it may go out through"
    );
    assert!(error.starts_with(&expected), "{error}");
}

async fn case_8_three_kinds_every_new_visitor_refused(before: LearnedBefore) {
    let t = every_new_visitor_refused(SimLadder::Three, before, "case 8").await;

    assert_eq!(
        t.routes(),
        [
            "light-a new refused",
            "heavy-a new refused",
            "heavy-a new refused"
        ]
    );
    // A refused visitor counts on no exit (owner, 2026-12-08): the climb goes through the same
    // exit, and only the top goes through another.
    assert_eq!(exits(&t), ["local", "local", "isp-1"]);
    refused_through_every_exit(&t, &h1());
}

async fn case_8b_four_kinds_every_new_visitor_refused(before: LearnedBefore) {
    let t = every_new_visitor_refused(SimLadder::Four, before, "case 8b").await;

    assert_eq!(
        t.routes(),
        [
            "light-a new refused",
            "heavy-b new refused",
            "heavy-b new refused"
        ]
    );
    assert_eq!(exits(&t), ["local", "local", "isp-1"]);
    refused_through_every_exit(&t, &h2());
}

/// A page not whole after a refusal takes the task no lower.
async fn case_8c_a_page_not_whole_after_a_refusal_keeps_the_climb(before: LearnedBefore) {
    let site: Site = Box::new(|v| {
        if *v.scraper == l1() {
            Answer::refused(v.scraper)
        } else if *v.scraper == h1() && v.exit == Some("local") {
            Answer::not_whole(v.scraper)
        } else {
            Answer::whole(v.scraper)
        }
    });
    let mut sim = Sim::new(SimLadder::Three, before, site).await;
    let t = sim.task(SITE, &[DOC]).await;
    say(&format!("case 8c, {before}"), &[&t]);

    assert_eq!(
        t.routes(),
        [
            "light-a new refused",
            "heavy-a new not whole",
            "light-b new whole"
        ]
    );
    assert_eq!(exits(&t), ["local", "local", "local"]);
    assert_eq!(t.status, Some(Ended::Success));
    one_at_a_time(&[&t]);
}

/// An exit's fault after a refusal takes the task no lower.
async fn case_8d_an_exit_fault_after_a_refusal_keeps_the_climb(before: LearnedBefore) {
    let site: Site = Box::new(|v| {
        if *v.scraper == l1() {
            Answer::refused(v.scraper)
        } else if *v.scraper == h1() && v.exit == Some("local") {
            Answer::fault(v.scraper, FailureReason::Connect)
        } else {
            Answer::whole(v.scraper)
        }
    });
    let mut sim = Sim::new(SimLadder::Three, before, site).await;
    let t = sim.task(SITE, &[DOC]).await;
    say(&format!("case 8d, {before}"), &[&t]);

    assert_eq!(
        t.routes(),
        [
            "light-a new refused",
            "heavy-a new connect",
            "heavy-a new whole"
        ]
    );
    assert_eq!(exits(&t), ["local", "local", "isp-1"]);
    assert_eq!(t.status, Some(Ended::Success));
    one_at_a_time(&[&t]);
}

async fn case_9_the_learned_rows_hold_l2_faster(before: LearnedBefore) {
    let mut sim = Sim::new(
        SimLadder::Four,
        before,
        Box::new(|v| Answer::whole(v.scraper)),
    )
    .await;
    sim.learn(
        SITE,
        vec![
            (
                Row::Kind {
                    scraper: l1(),
                    state: State::New,
                },
                whole(5.0, 3_000.0),
            ),
            (
                Row::Kind {
                    scraper: l2(),
                    state: State::New,
                },
                whole(5.0, 600.0),
            ),
        ],
    );
    let t = sim.task(SITE, &[DOC]).await;
    say(&format!("case 9, {before}"), &[&t]);

    assert_eq!(t.routes(), ["light-b new whole"]);
    one_at_a_time(&[&t]);
}

async fn case_10_a_screenshot_on_a_site_never_seen(before: LearnedBefore) {
    let mut sim = Sim::new(
        SimLadder::Four,
        before,
        Box::new(|v| Answer::whole(v.scraper)),
    )
    .await;
    let t = sim.task(SITE, &[DOC, PICTURE]).await;
    say(&format!("case 10, {before}"), &[&t]);

    assert_eq!(t.routes(), ["heavy-a new whole"]);
    one_at_a_time(&[&t]);
}

/// H1's new visitor refused twice on the site, both times through `local`, each refusal counted
/// on its kind's row and on its exit's, as a step counts it. Each refusal enters a route's chance
/// once: `local`'s node starts from its kind's counts less its own, then counts its own, so it
/// stands where `isp-1` stands, whose node starts from the kind's counts, the same two refusals.
/// The seed's cost then puts `local` first. Counted twice, `local` stood below `isp-1`.
async fn case_11_one_exits_refusals_lower_its_route_once(before: LearnedBefore) {
    let mut sim = Sim::new(
        SimLadder::Three,
        before,
        Box::new(|v| Answer::whole(v.scraper)),
    )
    .await;
    let refused_twice = judged(0.0, 2.0);
    sim.learn(
        SITE,
        vec![
            (
                Row::Kind {
                    scraper: h1(),
                    state: State::New,
                },
                refused_twice,
            ),
            (
                Row::Exit {
                    scraper: h1(),
                    kept: false,
                    seed: "local".into(),
                },
                refused_twice,
            ),
        ],
    );
    let t = sim.task(SITE, &[DOC, PICTURE]).await;
    say(&format!("case 11, {before}"), &[&t]);

    assert_eq!(t.routes(), ["heavy-a new whole"]);
    assert_eq!(exits(&t), ["local"]);
    // The door at even odds times the kind's node after its two refusals, (2 · 0.5) / 4: 0.125.
    // Counted twice, the node was (2 · 0.25) / 4, and the route 0.06.
    let note = &t.routes[0].note;
    assert!(note.contains("chance 0.12"), "{note}");
    one_at_a_time(&[&t]);
}

/// Each case runs twice: with the kinds of a running system, what they learned on the market's
/// other sites, and with nothing learned anywhere.
macro_rules! both {
    ($($case:ident),* $(,)?) => {
        /// What the kinds learned on the market's other sites.
        mod learned_on_the_market {
            $(
                #[tokio::test(start_paused = true)]
                async fn $case() {
                    super::$case(super::LearnedBefore::OfTheMarket).await;
                }
            )*
        }

        /// Nothing learned anywhere.
        mod nothing_learned_anywhere {
            $(
                #[tokio::test(start_paused = true)]
                async fn $case() {
                    super::$case(super::LearnedBefore::Nowhere).await;
                }
            )*
        }
    };
}

both!(
    case_1_every_kind_gets_the_page_whole,
    case_2_l1_not_whole_the_rest_whole,
    case_3_both_light_kinds_not_whole_both_browsers_whole,
    case_4_only_h2_and_its_session_pass,
    case_5_h1_passes_too_and_h2_has_no_free_place,
    case_5b_h1_refused_and_h2_has_no_free_place,
    case_6_one_of_two_sessions_refused,
    case_6_with_sessions_that_got_pages_before,
    case_7_both_sessions_and_light_new_visitors_refused,
    case_8_three_kinds_every_new_visitor_refused,
    case_8b_four_kinds_every_new_visitor_refused,
    case_8c_a_page_not_whole_after_a_refusal_keeps_the_climb,
    case_8d_an_exit_fault_after_a_refusal_keeps_the_climb,
    case_9_the_learned_rows_hold_l2_faster,
    case_10_a_screenshot_on_a_site_never_seen,
    case_11_one_exits_refusals_lower_its_route_once,
);
