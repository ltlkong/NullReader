use super::*;

#[test]
fn stock_chrome_shows_overlay_scrollbars_and_does_not_tell_pages_it_is_automated() {
    assert_eq!(
        stock_chrome(),
        Build::with_switches(vec![
            "--blink-settings=forceAndroidOverlayScrollbar=true".into(),
            "--disable-blink-features=AutomationControlled".into(),
        ])
    );
}
