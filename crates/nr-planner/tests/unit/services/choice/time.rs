use nr_shared::model::Format;

use super::*;

fn text_a(ms: u64) -> Kept {
    Kept {
        format: Format::from_static("text-a"),
        ms,
    }
}

/// With nothing kept back, a route is given what the task has left, and the step's note says
/// nothing of it.
#[test]
fn nothing_kept_back_gives_a_route_what_the_task_has_left() {
    let left = TimeLeft {
        task_ms: 5_000,
        kept: None,
    };
    assert_eq!(left.route_ms(), 5_000);
    assert_eq!(left.given(), None);
    assert_eq!(left.to_string(), "5000 ms the task has left");
}

/// What the task keeps back for its parse is taken off what it gives a route, and both its note and
/// its words say so.
#[test]
fn what_is_kept_back_for_the_parse_is_taken_off_a_routes_time() {
    let kept = text_a(1_500);
    let left = TimeLeft {
        task_ms: 5_000,
        kept: Some(&kept),
    };
    assert_eq!(left.route_ms(), 3_500);
    assert_eq!(
        left.given().as_deref(),
        Some(
            "given 3500 ms: the task's 5000 ms left less 1500 ms kept for its parse (text-a's usual)"
        )
    );
    assert_eq!(
        left.to_string(),
        "3500 ms a route is given (the task's 5000 ms left less 1500 ms kept for its parse, \
         text-a's usual)"
    );

    let kept = text_a(6_000);
    let left = TimeLeft {
        task_ms: 5_000,
        kept: Some(&kept),
    };
    assert_eq!(left.route_ms(), 0);
}
