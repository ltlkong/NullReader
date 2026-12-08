use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use super::{AtRest, Below, Sighting, Stand, Step, WALK_SCREENS, Walk};
use crate::actions::fake::{CountedActs, FakePage, FakeSight};

fn at(top: f64, height: f64) -> Stand {
    Stand {
        top,
        width: 800.0,
        view: 900.0,
        height,
    }
}

/// The page seen where `at` stands, no loader on it, nothing new and no request on its way.
fn seen(at: Stand) -> Sighting {
    Sighting {
        top: at.top,
        width: at.width,
        view: at.view,
        height: at.height,
        in_view: 0,
        below: None,
        above: None,
        new_content: 0,
        requests_open: 0,
    }
}

/// The next step from `at`, the page seen there with no loader.
fn step(walk: &mut Walk, at: Stand) -> Step {
    walk.next(&at, Some(&seen(at)))
}

#[test]
fn a_walk_goes_eight_screens_by_distance_the_last_only_as_far_as_that() {
    let mut walk = Walk::new(WALK_SCREENS);
    // Each screen's notches take the window a little further than asked.
    let mut top = 0.0;
    let mut steps = Vec::new();
    loop {
        match step(&mut walk, at(top, 50_000.0)) {
            Step::Wheel(by) => {
                steps.push(by);
                top += (by / 120.0).round().max(1.0) * 120.0;
            }
            step => {
                assert_eq!(step, Step::Over);
                break;
            }
        }
    }
    assert_eq!(
        steps,
        [900.0, 900.0, 900.0, 900.0, 900.0, 900.0, 900.0, 480.0]
    );
    assert_eq!(top, 7_200.0, "eight screens from where it began");
    assert_eq!(
        step(&mut walk, at(top, 50_000.0)),
        Step::Over,
        "and stays over"
    );
}

#[test]
fn a_walk_begins_where_the_window_stands_and_ends_with_the_page() {
    let mut walk = Walk::new(2);
    assert_eq!(step(&mut walk, at(1_000.0, 50_000.0)), Step::Wheel(900.0));
    assert_eq!(step(&mut walk, at(1_900.0, 50_000.0)), Step::Wheel(900.0));
    assert_eq!(step(&mut walk, at(2_800.0, 50_000.0)), Step::Over);

    let mut walk = Walk::new(WALK_SCREENS);
    assert_eq!(step(&mut walk, at(0.0, 2_500.0)), Step::Wheel(900.0));
    assert_eq!(step(&mut walk, at(900.0, 2_500.0)), Step::Wheel(900.0));
    assert_eq!(
        step(&mut walk, at(1_600.0, 2_500.0)),
        Step::Over,
        "no page below"
    );

    // A page that grows as it is walked is walked on while there is distance left.
    let mut walk = Walk::new(WALK_SCREENS);
    assert_eq!(step(&mut walk, at(0.0, 1_800.0)), Step::Wheel(900.0));
    assert_eq!(step(&mut walk, at(900.0, 4_000.0)), Step::Wheel(900.0));
}

#[test]
fn a_screen_the_wheel_did_not_move_is_scrolled_by_script_once() {
    let mut walk = Walk::new(WALK_SCREENS);
    assert_eq!(step(&mut walk, at(0.0, 9_000.0)), Step::Wheel(900.0));
    assert_eq!(step(&mut walk, at(0.0, 9_000.0)), Step::Script(900.0));
    // The script moved it: the walk goes on with the wheel.
    assert_eq!(step(&mut walk, at(900.0, 9_000.0)), Step::Wheel(900.0));
    assert_eq!(step(&mut walk, at(900.0, 9_000.0)), Step::Script(900.0));
    assert_eq!(
        step(&mut walk, at(900.0, 9_000.0)),
        Step::Over,
        "neither moved"
    );
}

#[test]
fn the_bounded_walk_ended_the_page_is_seen_for_its_loaders_below() {
    let mut walk = Walk::new(1);
    assert_eq!(walk.next(&at(0.0, 9_000.0), None), Step::Wheel(900.0));
    assert_eq!(walk.next(&at(900.0, 9_000.0), None), Step::Sight);
    assert_eq!(
        walk.next(&at(900.0, 9_000.0), Some(&seen(at(900.0, 9_000.0)))),
        Step::Over,
        "none below"
    );
}

#[test]
fn a_walk_goes_on_to_the_lowest_loader_below_while_screens_bring_something() {
    let mut walk = Walk::new(1);
    assert_eq!(step(&mut walk, at(0.0, 9_000.0)), Step::Wheel(900.0));
    let mut sighting = seen(at(900.0, 9_000.0));
    sighting.below = Some(Below {
        first_top: 2_500.0,
        lowest_bottom: 4_200.0,
    });
    // Down to the highest one's top without looking.
    assert_eq!(
        walk.next(&at(900.0, 9_000.0), Some(&sighting)),
        Step::Wheel(900.0)
    );
    // Past it, a screen on while one brought content or left a request on its way.
    assert_eq!(walk.next(&at(1_800.0, 9_000.0), None), Step::Sight);
    let brought = Sighting {
        new_content: 3,
        ..seen(at(1_800.0, 9_000.0))
    };
    assert_eq!(
        walk.next(&at(1_800.0, 9_000.0), Some(&brought)),
        Step::Wheel(900.0)
    );
    assert_eq!(walk.next(&at(2_700.0, 9_000.0), None), Step::Sight);
    let asking = Sighting {
        requests_open: 1,
        ..seen(at(2_700.0, 9_000.0))
    };
    assert_eq!(
        walk.next(&at(2_700.0, 9_000.0), Some(&asking)),
        Step::Wheel(600.0),
        "no lower than the lowest one's bottom"
    );
    assert_eq!(walk.next(&at(3_300.0, 9_000.0), None), Step::Over);
}

#[test]
fn a_walk_to_the_loaders_below_stops_at_a_screen_that_brought_nothing() {
    let mut walk = Walk::new(1);
    assert_eq!(step(&mut walk, at(0.0, 9_000.0)), Step::Wheel(900.0));
    let mut sighting = seen(at(900.0, 9_000.0));
    sighting.below = Some(Below {
        first_top: 1_000.0,
        lowest_bottom: 8_000.0,
    });
    assert_eq!(
        walk.next(&at(900.0, 9_000.0), Some(&sighting)),
        Step::Sight,
        "already past the highest one's top"
    );
    assert_eq!(
        walk.next(&at(900.0, 9_000.0), Some(&seen(at(900.0, 9_000.0)))),
        Step::Over
    );

    // A screen that did not move ends it, whatever the page says.
    let mut walk = Walk::new(1);
    assert_eq!(step(&mut walk, at(0.0, 9_000.0)), Step::Wheel(900.0));
    sighting.below = Some(Below {
        first_top: 5_000.0,
        lowest_bottom: 8_000.0,
    });
    assert_eq!(
        walk.next(&at(900.0, 9_000.0), Some(&sighting)),
        Step::Wheel(900.0)
    );
    assert_eq!(walk.next(&at(900.0, 9_000.0), None), Step::Over);
}

#[test]
fn a_loader_below_is_walked_to_no_lower_than_the_tallest_picture() {
    let mut walk = Walk::new(1);
    assert_eq!(step(&mut walk, at(0.0, 90_000.0)), Step::Wheel(900.0));
    let mut sighting = seen(at(900.0, 90_000.0));
    sighting.below = Some(Below {
        first_top: 80_000.0,
        lowest_bottom: 85_000.0,
    });
    assert_eq!(
        walk.next(&at(900.0, 90_000.0), Some(&sighting)),
        Step::Wheel(900.0)
    );
    assert_eq!(walk.next(&at(28_800.0, 90_000.0), None), Step::Wheel(300.0));
    assert_eq!(walk.next(&at(29_100.0, 90_000.0), None), Step::Over);
}

/// A walk of `screens` over at `top` of a page `height` high.
fn over(screens: u32, top: f64, height: f64) -> Walk {
    let mut walk = Walk::new(screens);
    walk.next(&at(0.0, height), None);
    walk.next(&at(top, height), Some(&seen(at(top, height))));
    walk
}

#[test]
fn a_walk_over_walks_on_when_the_page_grew_within_its_reach() {
    // Over at the end of a page 2,500 high, eight screens' reach.
    let mut walk = over(WALK_SCREENS, 1_600.0, 2_500.0);
    assert_eq!(walk.rest(&seen(at(1_600.0, 2_500.0))), AtRest::Done);
    assert_eq!(walk.rest(&seen(at(1_600.0, 6_000.0))), AtRest::WalkOn);
    assert_eq!(step(&mut walk, at(1_600.0, 6_000.0)), Step::Wheel(900.0));

    // Grown only past what it saw of its reach: two screens and a window's height below, all seen.
    let mut walk = over(2, 1_800.0, 50_000.0);
    assert_eq!(walk.rest(&seen(at(1_800.0, 60_000.0))), AtRest::Done);

    // A walk not over walks on.
    assert_eq!(Walk::new(2).rest(&seen(at(0.0, 9_000.0))), AtRest::WalkOn);
}

#[test]
fn a_walk_over_brings_loaders_in_the_view_back_two_screens_away() {
    let loaders = |top: f64, height: f64| Sighting {
        in_view: 2,
        ..seen(at(top, height))
    };
    let mut walk = over(WALK_SCREENS, 7_200.0, 50_000.0);
    assert_eq!(
        walk.rest(&loaders(7_200.0, 50_000.0)),
        AtRest::BringBack(-1_800.0)
    );
    assert_eq!(
        walk.rest(&loaders(7_200.0, 50_000.0)),
        AtRest::BringBack(-1_800.0),
        "each rest"
    );
    // Down when the page has no room above, as far as either side has room, and not at all when its
    // view shows it whole.
    assert_eq!(
        walk.rest(&loaders(1_000.0, 9_000.0)),
        AtRest::BringBack(1_800.0)
    );
    assert_eq!(
        walk.rest(&loaders(500.0, 2_000.0)),
        AtRest::BringBack(600.0)
    );
    assert_eq!(
        walk.rest(&loaders(700.0, 2_000.0)),
        AtRest::BringBack(-700.0)
    );
    assert_eq!(walk.rest(&loaders(0.0, 900.0)), AtRest::BringBack(0.0));
}

#[test]
fn a_walk_over_looks_back_once_to_the_highest_loader_above() {
    let mut walk = over(WALK_SCREENS, 7_200.0, 50_000.0);
    let above = Sighting {
        above: Some(1_200.0),
        ..seen(at(7_200.0, 50_000.0))
    };
    // Loaders in the view are brought back first.
    assert_eq!(
        walk.rest(&Sighting {
            in_view: 1,
            ..above
        }),
        AtRest::BringBack(-1_800.0)
    );
    assert_eq!(walk.rest(&above), AtRest::LookBack(-6_000.0));
    assert_eq!(walk.rest(&above), AtRest::Done, "once");
}

#[tokio::test(start_paused = true)]
async fn the_wheel_turns_in_notches_at_the_pointer_about_50_ms_a_screen() {
    let page = FakePage::high(10_000.0);
    let started = Instant::now();
    Walk::new(WALK_SCREENS).down(&page, None).await.unwrap();
    assert_eq!(page.top(), 4_800.0, "eight screens of 600");
    let calls = page.calls();
    assert!(calls[0].starts_with("move "), "{calls:?}");
    let (x, y) = page.window.lock().unwrap().pointer.unwrap();
    assert!((240.0..=560.0).contains(&x) && (180.0..=420.0).contains(&y));
    assert_eq!(calls[1..], vec!["wheel by 0,120"; 40], "at the pointer");
    // Five notches a screen, the last of each sent 37 to 40 ms after its first.
    let took = started.elapsed();
    assert!(
        (Duration::from_millis(296)..=Duration::from_millis(320)).contains(&took),
        "{took:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_with_no_root_to_measure_fails_the_walk() {
    let page = FakePage {
        answers: vec![("scrollHeight", serde_json::json!([0.0, 800.0, 600.0, null]))],
        ..FakePage::default()
    };
    let err = Walk::new(WALK_SCREENS).down(&page, None).await.unwrap_err();
    assert!(
        matches!(&err, crate::actions::PageError::Tool(why) if why.contains("no root element")),
        "{err:?}"
    );
}

/// A request's own `scroll` begins an act at each screen the wheel turns down, a screen the page's
/// script scrolls once the wheel did not move it none of its own; the default walk's screens are no
/// acts.
#[tokio::test(start_paused = true)]
async fn each_screen_of_a_requests_scroll_is_an_act_and_the_default_walks_none() {
    let counted = Arc::new(CountedActs::default());
    let page = FakePage::high(10_000.0);
    Walk::new(3)
        .acting(counted.clone())
        .down(&page, None)
        .await
        .unwrap();
    assert_eq!((page.top(), counted.began()), (1_800.0, 3));

    let locked = FakePage::high(10_000.0);
    locked.window.lock().unwrap().wheel_locked = true;
    Walk::new(2)
        .acting(counted.clone())
        .down(&locked, None)
        .await
        .unwrap();
    assert_eq!((locked.top(), counted.began()), (1_200.0, 5));

    // The default walk, down and at rest, tells none.
    let page = FakePage::high(10_000.0);
    let mut walk = Walk::new(WALK_SCREENS);
    let mut sight = FakeSight::resting_at(Instant::now());
    walk.down(&page, Some(&mut sight)).await.unwrap();
    walk.at_rest(&page, &mut sight).await.unwrap();
    assert!(walk.moved());
    assert_eq!(counted.began(), 5);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_locked_its_scrolling_is_walked_by_its_script() {
    let page = FakePage::high(10_000.0);
    page.window.lock().unwrap().wheel_locked = true;
    let mut walk = Walk::new(3);
    walk.down(&page, None).await.unwrap();
    assert_eq!(page.top(), 1_800.0);
    let scripted = page
        .calls()
        .iter()
        .filter(|c| c.starts_with("script"))
        .count();
    assert_eq!(scripted, 3, "a screen each");

    // One that stops its script's scroll too ends the walk where it is.
    let page = FakePage::high(10_000.0);
    {
        let mut window = page.window.lock().unwrap();
        window.wheel_locked = true;
        window.script_locked = true;
    }
    Walk::new(WALK_SCREENS).down(&page, None).await.unwrap();
    assert_eq!(page.top(), 0.0);
    let calls = page.calls();
    assert_eq!(
        calls.len(),
        1 + 5 + 1,
        "one screen of notches, one script: {calls:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_walk_that_sees_the_page_goes_on_to_its_loaders_below() {
    let page = FakePage::high(10_000.0);
    let mut sight = FakeSight {
        below: Some(Below {
            first_top: 2_500.0,
            lowest_bottom: 4_000.0,
        }),
        new_content: 1,
        ..FakeSight::default()
    };
    Walk::new(2).down(&page, Some(&mut sight)).await.unwrap();
    // Two screens of 600, two more to the highest one's top, then on while each brought something
    // until the view's lower edge passed the lowest one's bottom.
    assert_eq!(page.top(), 3_480.0);
    assert_eq!(sight.sightings, 4);

    // Past the highest one's top, a screen that brought nothing ends it.
    let page = FakePage::high(10_000.0);
    let mut sight = FakeSight {
        below: Some(Below {
            first_top: 2_500.0,
            lowest_bottom: 4_000.0,
        }),
        ..FakeSight::default()
    };
    Walk::new(2).down(&page, Some(&mut sight)).await.unwrap();
    assert_eq!(page.top(), 2_400.0);
}

#[tokio::test(start_paused = true)]
async fn a_walk_at_rest_brings_the_loaders_in_the_view_back() {
    let page = FakePage::high(10_000.0);
    let mut sight = FakeSight::default();
    let mut walk = Walk::new(2);
    walk.down(&page, Some(&mut sight)).await.unwrap();
    assert_eq!(page.top(), 1_200.0);
    let walked = page.calls().len();
    sight.in_view = 2;
    assert!(walk.at_rest(&page, &mut sight).await.unwrap());
    assert_eq!(page.top(), 1_200.0, "back where it stood");
    assert_eq!(sight.brought_back, 1);
    let calls = page.calls();
    let (away, back) = calls[walked..].split_at(10);
    assert_eq!(away, vec!["wheel by 0,-120"; 10], "two screens up");
    assert_eq!(back, vec!["wheel by 0,120"; 10], "and back");
    // Brought back, they are not again; nothing above: done.
    assert!(!walk.at_rest(&page, &mut sight).await.unwrap());
    assert_eq!(sight.brought_back, 1);
}

#[tokio::test(start_paused = true)]
async fn a_walk_at_rest_looks_back_once_and_walks_on_a_page_that_grew() {
    let page = FakePage::high(1_500.0);
    let mut sight = FakeSight::default();
    let mut walk = Walk::new(WALK_SCREENS);
    walk.down(&page, Some(&mut sight)).await.unwrap();
    assert_eq!(page.top(), 900.0, "the page's end");
    sight.above = Some(300.0);
    let walked = page.calls().len();
    assert!(walk.at_rest(&page, &mut sight).await.unwrap());
    assert_eq!(page.top(), 300.0, "the loader's top to the view's top");
    assert_eq!(page.calls()[walked..], vec!["wheel by 0,-120"; 5]);
    assert!(!walk.at_rest(&page, &mut sight).await.unwrap(), "once");

    // The page grew below what the walk saw: it walks on, to its eight screens from where it began.
    page.window.lock().unwrap().height = 10_000.0;
    assert!(walk.at_rest(&page, &mut sight).await.unwrap());
    assert_eq!(page.top(), 4_860.0);
}

#[tokio::test(start_paused = true)]
async fn a_walk_is_taken_back_to_where_it_began() {
    let page = FakePage::high(10_000.0);
    page.window.lock().unwrap().top = 300.0;
    let mut walk = Walk::new(2);
    walk.down(&page, None).await.unwrap();
    assert_eq!(page.top(), 1_500.0);
    walk.back(&page).await.unwrap();
    assert_eq!(page.top(), 300.0);
    assert_eq!(
        page.calls()[11..],
        vec!["wheel by 0,-120"; 10],
        "the wheel, back up"
    );

    // By the page's script when the wheel does not move it.
    let mut walk = Walk::new(2);
    walk.down(&page, None).await.unwrap();
    page.window.lock().unwrap().wheel_locked = true;
    walk.back(&page).await.unwrap();
    assert_eq!(page.top(), 300.0);
    assert_eq!(page.calls().last().unwrap(), "script scroll by -1200");

    // A walk that did not move the window takes nothing back.
    let page = FakePage::default();
    let mut walk = Walk::new(WALK_SCREENS);
    walk.down(&page, None).await.unwrap();
    walk.back(&page).await.unwrap();
    assert!(page.calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_walk_is_taken_back_exactly_and_not_when_it_stands_there() {
    // The page moved the window after the walk: the notches take it most of the way back, the
    // page's script what they leave.
    let page = FakePage::high(10_000.0);
    page.window.lock().unwrap().top = 300.0;
    let mut walk = Walk::new(2);
    walk.down(&page, None).await.unwrap();
    let walked = page.calls().len();
    page.window.lock().unwrap().top = 1_550.0;
    walk.back(&page).await.unwrap();
    assert_eq!(page.top(), 300.0);
    let calls = page.calls();
    assert_eq!(
        calls[walked..walked + 10],
        vec!["wheel by 0,-120"; 10],
        "{calls:?}"
    );
    assert_eq!(calls.last().unwrap(), "script scroll by -50", "{calls:?}");

    // The page took the window back to where the walk began itself: nothing is sent.
    let mut walk = Walk::new(2);
    walk.down(&page, None).await.unwrap();
    let walked = page.calls().len();
    page.window.lock().unwrap().top = 300.0;
    walk.back(&page).await.unwrap();
    assert_eq!(page.calls().len(), walked);
}
