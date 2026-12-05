use super::*;

#[test]
fn stock_chrome_does_not_tell_pages_it_is_automated() {
    assert_eq!(
        stock_chrome(),
        Build::with_switches(vec!["--disable-blink-features=AutomationControlled".into()])
    );
}
