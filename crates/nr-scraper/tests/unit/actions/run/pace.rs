#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use std::time::Duration;

use tokio::time::Instant;

use super::{Hand, Strokes, click, hold, move_to, press, strokes, type_text, wander};
use crate::actions::Walk;
use crate::actions::fake::FakePage;
use crate::actions::page::{Page, PageError};

/// The point an event names, `verb x,y`.
fn at(event: &str) -> (f64, f64) {
    let (_, point) = event.split_once(' ').unwrap();
    let (x, y) = point.split_once(',').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

fn ms(from: Instant, to: Instant) -> Duration {
    to - from
}

#[tokio::test(start_paused = true)]
async fn a_click_glides_to_a_point_of_the_boxs_middle_then_presses_holds_and_releases() {
    for _ in 0..50 {
        let page = FakePage::with(&["#b"]);
        click(&page, "#b").await.unwrap();
        let input = page.inputs();
        let verbs: Vec<&str> = input
            .iter()
            .map(|(_, e)| e.split(' ').next().unwrap())
            .collect();
        assert_eq!(verbs, ["move", "move", "move", "down", "up"], "{input:?}");
        let (pressed, point) = (input[3].0, at(&input[3].1));
        // The glide ends where the button is pressed and released.
        assert_eq!(at(&input[2].1), point);
        assert_eq!(at(&input[4].1), point);
        // The middle 60% of the 100 by 40 box about (400, 300).
        assert!((370.0..=430.0).contains(&point.0), "{point:?}");
        assert!((288.0..=312.0).contains(&point.1), "{point:?}");
        let glide = ms(input[0].0, input[2].0);
        assert!(
            (Duration::from_millis(15)..=Duration::from_millis(25)).contains(&glide),
            "{glide:?}"
        );
        assert_eq!(input[2].0, pressed, "pressed as the glide ends");
        let held = ms(pressed, input[4].0);
        assert!(
            (Duration::from_millis(10)..=Duration::from_millis(20)).contains(&held),
            "{held:?}"
        );
        // With no known position, the glide began a short way off, inside the view.
        let first = at(&input[0].1);
        assert!((0.0..800.0).contains(&first.0) && (0.0..600.0).contains(&first.1));
        assert!(
            (first.0 - point.0).hypot(first.1 - point.1) <= 120.0,
            "{first:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_click_on_what_the_page_lacks_sends_nothing() {
    let page = FakePage::default();
    assert!(click(&page, "#no").await.is_err());
    assert!(page.inputs().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_move_glides_from_where_the_pointer_stands() {
    let page = FakePage::default();
    page.pointer_move(100.0, 100.0).await.unwrap();
    move_to(&page, 200.0, 150.0).await.unwrap();
    let input = page.inputs();
    assert_eq!(input.len(), 4, "{input:?}");
    assert!(input[1..].iter().all(|(_, e)| e.starts_with("move ")));
    assert_eq!(at(&input[3].1), (200.0, 150.0));
    // The waypoints lie between, near the straight line.
    for (_, e) in &input[1..3] {
        let (x, y) = at(e);
        assert!((100.0..=200.0).contains(&x), "{e}");
        let line = 100.0 + (x - 100.0) / 2.0;
        assert!((y - line).abs() < 20.0, "{e}");
    }
    let glide = ms(input[1].0, input[3].0);
    assert!((Duration::from_millis(15)..=Duration::from_millis(25)).contains(&glide));
    assert_eq!(page.pointer(), Some((200.0, 150.0)));
}

#[tokio::test(start_paused = true)]
async fn typing_spaces_its_characters_as_a_quick_hand() {
    let page = FakePage::default();
    type_text(&page, "lamp").await.unwrap();
    let input = page.inputs();
    let typed: Vec<&str> = input.iter().map(|(_, e)| e.as_str()).collect();
    assert_eq!(typed, ["type l", "type a", "type m", "type p"]);
    for pair in input.windows(2) {
        let gap = ms(pair[0].0, pair[1].0);
        assert!(
            (Duration::from_millis(5)..=Duration::from_millis(15)).contains(&gap),
            "{gap:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_walk_and_a_click_share_where_the_pointer_stands() {
    let page = FakePage::high(3000.0);
    page.present.lock().unwrap().insert("#b".into());
    // The walk brings the pointer onto the page; the click glides from there.
    Walk::new(1).down(&page, None).await.unwrap();
    let brought = page.pointer().unwrap();
    click(&page, "#b").await.unwrap();
    let clicked = page.pointer().unwrap();
    assert_ne!(brought, clicked);
    // The walk after it turns the wheel where the click left the pointer, moving it no more.
    let before = page.inputs().len();
    Walk::new(1).down(&page, None).await.unwrap();
    let after: Vec<String> = page.inputs()[before..]
        .iter()
        .map(|(_, e)| e.clone())
        .collect();
    assert!(!after.is_empty());
    assert!(
        after.iter().all(|e| e.starts_with("wheel by ")),
        "{after:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_unit_presses_and_holds_with_the_requests_hand() {
    let page = FakePage::default();
    page.pointer_move(100.0, 100.0).await.unwrap();
    press(&page, (300.0, 200.0)).await.unwrap();
    let verbs: Vec<String> = page.inputs()[1..].iter().map(|(_, e)| e.clone()).collect();
    assert_eq!(verbs.len(), 5, "{verbs:?}");
    assert!(verbs[..3].iter().all(|e| e.starts_with("move ")));
    assert_eq!(at(&verbs[3]), (300.0, 200.0));
    assert!(verbs[3].starts_with("down ") && verbs[4].starts_with("up "));
    // Held while the work given runs, let go however it ends.
    let before = page.inputs().len();
    let held = hold(&page, (310.0, 210.0), async { 7 }).await.unwrap();
    assert_eq!(held, 7);
    let input = page.inputs();
    assert!(
        input[input.len() - 2].1.starts_with("down 310,210"),
        "{input:?}"
    );
    assert!(
        input[input.len() - 1].1.starts_with("up 310,210"),
        "{input:?}"
    );
    assert!(input.len() > before + 2);
}

#[tokio::test(start_paused = true)]
async fn a_wandering_hand_glides_over_the_views_middle_until_dropped() {
    let page = FakePage::default();
    let wandered = tokio::time::timeout(Duration::from_secs(2), wander(&page)).await;
    assert!(wandered.is_err(), "it wanders until dropped");
    let input = page.inputs();
    assert!(input.len() >= 3 * 4, "{input:?}");
    for (_, e) in &input {
        assert!(e.starts_with("move "), "{e}");
    }
    let last = at(&input[input.len() - 1].1);
    assert!((0.0..800.0).contains(&last.0) && (0.0..600.0).contains(&last.1));
}

#[tokio::test(start_paused = true)]
async fn a_hand_put_on_moves_only_while_a_wait_runs() {
    let page = FakePage::default();
    let mut hand = Hand::default();
    // Off, it moves nothing.
    hand.during(tokio::time::sleep(Duration::from_secs(1)))
        .await
        .unwrap();
    assert!(page.inputs().is_empty());
    hand.on(&page);
    let waited = hand
        .during(async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            7
        })
        .await
        .unwrap();
    assert_eq!(waited, 7);
    let moved = page.inputs().len();
    assert!(moved >= 3 * 4, "{:?}", page.inputs());
    assert!(page.inputs().iter().all(|(_, e)| e.starts_with("move ")));
    // Between two waits it rests; on the next it goes on.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(page.inputs().len(), moved);
    hand.during(tokio::time::sleep(Duration::from_secs(2)))
        .await
        .unwrap();
    assert!(page.inputs().len() > moved);
    // Taken off, it moves no more.
    hand.off();
    let before = page.inputs().len();
    hand.during(tokio::time::sleep(Duration::from_secs(2)))
        .await
        .unwrap();
    assert_eq!(page.inputs().len(), before);
}

#[tokio::test(start_paused = true)]
async fn a_page_gone_to_another_document_under_the_hand_takes_it_off_and_the_wait_goes_on() {
    let page = FakePage {
        fails: Some(PageError::Moved("a new document".into())),
        ..FakePage::default()
    };
    let mut hand = Hand::default();
    hand.on(&page);
    let started = tokio::time::Instant::now();
    let waited = hand
        .during(async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            7
        })
        .await
        .unwrap();
    assert_eq!(waited, 7);
    assert_eq!(started.elapsed(), Duration::from_secs(1));
    assert!(hand.wandering.is_none());
    assert!(page.inputs().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_hand_the_page_refuses_fails_the_wait() {
    let page = FakePage {
        fails: Some(PageError::Tool("the tool went away".into())),
        ..FakePage::default()
    };
    let mut hand = Hand::default();
    hand.on(&page);
    let waited = hand
        .during(tokio::time::sleep(Duration::from_secs(1)))
        .await;
    assert!(matches!(waited, Err(PageError::Tool(_))), "{waited:?}");
    assert!(hand.wandering.is_none());
}

/// The hand's strokes: each a glide ending on a point of the view's middle share, then a pause.
#[tokio::test(start_paused = true)]
async fn strokes_glide_over_the_views_middle_each_followed_by_its_pause() {
    let made = Strokes {
        count: 3,
        over: [0.3, 0.7],
        pause_ms: 200,
    };
    for _ in 0..20 {
        let page = FakePage::default();
        let started = Instant::now();
        strokes(&page, &made).await.unwrap();
        let took = started.elapsed();
        assert!(
            (Duration::from_millis(645)..=Duration::from_millis(675)).contains(&took),
            "{took:?}"
        );
        let input = page.inputs();
        assert_eq!(input.len(), 3 * 3, "three glides of three moves: {input:?}");
        for glide in input.chunks(3) {
            let (x, y) = at(&glide[2].1);
            assert!(
                (240.0..=560.0).contains(&x) && (180.0..=420.0).contains(&y),
                "{glide:?}"
            );
        }
        // Each glide after the first begins once the stroke before paused.
        assert!(
            ms(input[2].0, input[3].0) >= Duration::from_millis(200),
            "{input:?}"
        );
    }
}
