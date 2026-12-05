use nr_shared::model::{Failure, FailureReason, SessionRef, StepId};
use nr_testing::kinds::{heavy_a, light_a};

use super::*;
use crate::services::choice::sample::{failure, light_b, read, step};

fn course(task: &TaskSnapshot) -> Course {
    Course::of(&ended(task), 3)
}

fn route(kind: ScraperKind, exit: &str) -> RouteId {
    RouteId {
        scraper: kind,
        state: State::New,
        exit: Some(exit.into()),
        session: None,
    }
}

#[test]
fn what_runs_is_set_and_neither_reported_nor_given_up() {
    let task = read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, heavy_a(), Some("isp-2")),
        ],
        &[(0, failure(FailureReason::Blocked))],
    );
    let ended_ids: Vec<StepId> = ended(&task).iter().map(|e| e.step.id).collect();
    let running_ids: Vec<StepId> = running(&task).iter().map(|s| s.id).collect();
    assert_eq!((ended_ids, running_ids), (vec![0], vec![1]));
    assert_eq!(
        UnderWay::of(running(&task)[0]),
        UnderWay {
            scraper: heavy_a(),
            exit: Some("isp-2".into())
        }
    );
}

#[test]
fn the_routes_refused_are_held_once_each_in_the_order_refused() {
    let refused = || failure(FailureReason::Blocked);
    let course = course(&read(
        vec![
            step(0, heavy_a(), Some("isp-2")),
            step(1, heavy_a(), Some("isp-1")),
            step(2, heavy_a(), Some("isp-2")),
            step(3, light_a(), Some("isp-3")),
        ],
        &[
            (0, refused()),
            (1, refused()),
            (2, refused()),
            (3, failure(FailureReason::RateLimited)),
        ],
    ));
    assert_eq!(
        course.refusals,
        [route(heavy_a(), "isp-2"), route(heavy_a(), "isp-1")]
    );
    assert!(course.refused_through(&heavy_a(), Some("isp-1")));
    assert!(!course.refused_through(&heavy_a(), Some("isp-3")));
    assert!(
        !course.refused_through(&light_a(), Some("isp-3")),
        "a slowed exit is no refusal"
    );
    assert!(course.ends.is_none(), "a refusal ends nothing by itself");
}

/// A page not whole leaves its kind out for the rest of the task, whatever its class, and says
/// nothing of its exit.
#[test]
fn a_page_not_whole_leaves_its_kind_out_whatever_its_class() {
    let light = course(&read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, light_a(), Some("isp-2")),
        ],
        &[
            (0, failure(FailureReason::NotWhole)),
            (1, failure(FailureReason::NotWhole)),
        ],
    ));
    assert_eq!(
        light.kinds_left_out,
        [light_a()],
        "once, the other light kind stays"
    );
    assert!(light.avoided_exits.is_empty(), "the site's, not its exit's");
    let both = course(&read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, light_b(), Some("isp-1")),
        ],
        &[
            (0, failure(FailureReason::NotWhole)),
            (1, failure(FailureReason::NotWhole)),
        ],
    ));
    assert_eq!(both.kinds_left_out, [light_a(), light_b()]);
    let heavy = course(&read(
        vec![step(0, heavy_a(), Some("isp-1"))],
        &[(0, failure(FailureReason::NotWhole))],
    ));
    assert_eq!(heavy.kinds_left_out, [heavy_a()], "a browser's too");
    assert!(heavy.avoided_exits.is_empty());
}

/// A reply a browser does not take as a page leaves its kind out for the rest of the task, whatever
/// its class, and says nothing of its exit or the site.
#[test]
fn a_reply_that_is_no_page_to_its_kind_leaves_that_kind_out() {
    let not_a_page = || Failure::new(FailureReason::NotAPage, "no page");
    let course = course(&read(
        vec![step(0, heavy_a(), Some("isp-1"))],
        &[(0, not_a_page())],
    ));
    assert_eq!(course.kinds_left_out, [heavy_a()]);
    assert!(
        course.avoided_exits.is_empty(),
        "its kind's, not its exit's"
    );
    assert!(course.refusals.is_empty() && course.ends.is_none());
}

#[test]
fn what_a_route_marked_holds_for_the_task_at_once() {
    let mut steps = vec![
        step(0, heavy_a(), Some("isp-1")),
        step(1, heavy_a(), Some("isp-2")),
        step(2, heavy_a(), Some("isp-3")),
    ];
    steps[2].proxy.as_mut().unwrap().group = Some("dc".into());
    let marked = course(&read(
        steps,
        &[
            (0, failure(FailureReason::RateLimited)),
            (1, failure(FailureReason::ProxyUnavailable)),
            (2, failure(FailureReason::ProxyConnect)),
        ],
    ));
    assert_eq!(marked.slowed, ["isp-1"]);
    assert_eq!(marked.down, ["isp-2"]);
    assert_eq!(marked.left_out, [GroupKey::of("isp-3", Some("dc"))]);
}

#[test]
fn a_session_found_dead_is_held_by_the_course() {
    let mut steps = vec![step(0, light_a(), Some("isp-1"))];
    steps[0].route = nr_shared::model::Route::Session(SessionRef {
        storage_key: "s/1".into(),
        scraper: heavy_a(),
        created_at_ms: 0,
        expires_at_ms: 1,
        proven: false,
    });
    let expired = Failure::new(FailureReason::SessionExpired, "stale");
    let dead = course(&read(steps, &[(0, expired)]));
    assert_eq!(dead.dead_sessions, ["s/1"]);
    assert!(dead.refusals.is_empty(), "an expired session is no refusal");
}

/// A session the site refused is blamed, not the kind or the route.
#[test]
fn a_session_the_site_refused_counts_no_refusal_and_another_session_is_another_route() {
    let carrying = |id: StepId, key: &str| {
        let mut one = step(id, light_a(), Some("isp-1"));
        one.route = nr_shared::model::Route::Session(SessionRef {
            storage_key: key.into(),
            scraper: heavy_a(),
            created_at_ms: 0,
            expires_at_ms: 1,
            proven: false,
        });
        one
    };
    let task = read(
        vec![carrying(0, "s/1"), carrying(1, "s/2")],
        &[
            (0, failure(FailureReason::Blocked)),
            (1, failure(FailureReason::Captcha)),
        ],
    );
    let routes: Vec<RouteId> = ended(&task).iter().map(Ended::route).collect();
    assert_eq!(routes[0].session.as_deref(), Some("s/1"));
    assert_eq!(routes[1].session.as_deref(), Some("s/2"));
    assert_ne!(routes[0], routes[1], "two sessions through one exit");
    let refused = course(&task);
    assert!(refused.refusals.is_empty());
    assert!(refused.ends.is_none());
    assert_eq!(refused.dead_sessions, ["s/1", "s/2"]);
}

#[test]
fn a_refused_new_visitor_counts_its_exit_and_a_refused_session_route_does_not() {
    let refused = course(&read(
        vec![step(0, heavy_a(), Some("isp-1"))],
        &[(0, failure(FailureReason::Blocked))],
    ));
    assert_eq!(refused.avoided_exits.get(&Some("isp-1".into())), Some(&1));

    let mut carrying = step(0, heavy_a(), Some("isp-1"));
    carrying.route = nr_shared::model::Route::Session(SessionRef {
        storage_key: "s/1".into(),
        scraper: heavy_a(),
        created_at_ms: 0,
        expires_at_ms: 1,
        proven: false,
    });
    let session = course(&read(
        vec![carrying],
        &[(0, failure(FailureReason::Blocked))],
    ));
    assert!(session.avoided_exits.is_empty(), "the session is blamed");
}

/// A warm route whose page was gone leaves that warm route out for the rest of the task, its kind
/// and exit counting nothing else.
#[test]
fn a_warm_route_whose_page_was_gone_is_held_as_gone() {
    let mut warm = step(0, heavy_a(), Some("isp-1"));
    warm.route = nr_shared::model::Route::Warm {
        instance: "heavy-a-1".into(),
    };
    let gone = course(&read(
        vec![warm],
        &[(0, failure(FailureReason::NoParkedPage))],
    ));
    assert_eq!(gone.warm_gone, [(heavy_a(), Some("isp-1".to_string()))]);
    assert!(gone.kinds_left_out.is_empty());
    assert!(gone.avoided_exits.is_empty());
    assert!(gone.refusals.is_empty() && gone.ends.is_none());
}
