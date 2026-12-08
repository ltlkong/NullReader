use super::*;

fn made(window: Window) -> serde_json::Value {
    let mut target = CreateTargetParams::new("about:blank");
    window.bound(&mut target);
    serde_json::to_value(&target).unwrap()
}

#[test]
fn a_placed_window_is_made_with_its_bounds() {
    assert_eq!(
        made(Window::sized(1611, 934).at(137, 61)),
        serde_json::json!({
            "url": "about:blank",
            "newWindow": true,
            "left": 137,
            "top": 61,
            "width": 1611,
            "height": 934,
        })
    );
}

#[test]
fn a_window_only_sized_is_put_where_the_browser_puts_it() {
    assert_eq!(
        made(Window::sized(1366, 768)),
        serde_json::json!({
            "url": "about:blank",
            "newWindow": true,
            "width": 1366,
            "height": 768,
        })
    );
}
