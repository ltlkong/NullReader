use nr_testing::site::{Drops, PassThrough, Refuses};

/// Takes `utm_source` for tracking.
fn sent_home(asked: &str, served: &str) -> bool {
    super::sent_home(asked, served, &Drops("utm_source")).unwrap()
}

#[test]
fn sent_home_from_a_deeper_address() {
    assert!(sent_home("https://www.a.example/p/1", "https://a.example/"));
    assert!(sent_home(
        "https://a.example/p/1",
        "https://a.example/?utm_source=x"
    ));
    assert!(!sent_home("https://a.example/", "https://a.example/"));
    assert!(!sent_home("https://a.example/p/1", "https://a.example/p/1"));
    assert!(!sent_home("https://a.example/p/1", "https://b.example/"));
    // A tracking parameter is no part of what was asked, as the cleaner tells it.
    assert!(sent_home(
        "https://a.example/p/1?utm_source=x",
        "https://a.example/?utm_source=x"
    ));
    assert!(
        !super::sent_home(
            "https://a.example/p/1?utm_source=x",
            "https://a.example/?utm_source=x",
            &PassThrough
        )
        .unwrap()
    );
    // What was asked survives in the query: a search page, not home.
    assert!(!sent_home(
        "https://a.example/search?q=shoes",
        "https://a.example/?q=shoes"
    ));
    // A hash route is a path.
    assert!(!sent_home("https://a.example/p", "https://a.example/#/p"));
    assert!(sent_home("https://a.example/#!/p", "https://a.example/#"));
}

/// The addresses are cleaned only to tell what the query kept.
#[test]
fn sent_home_untold_when_the_rules_refuse_an_address() {
    let refuses = Refuses("a.example");
    let untold = super::sent_home("https://a.example/p/1", "https://a.example/", &refuses);
    assert!(
        matches!(&untold, Err(why) if why.contains("https://a.example/p/1") && why.contains("\"a.example\"")),
        "{untold:?}"
    );
    assert_eq!(
        super::sent_home("https://a.example/p/1", "https://a.example/p/1", &refuses),
        Ok(false)
    );
    assert_eq!(
        super::sent_home("https://a.example/p/1", "https://b.example/", &refuses),
        Ok(false)
    );
}

fn check_address(asked: &str, served: &str) -> bool {
    let base = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    super::check_address(asked, served, &base.lists)
}

#[test]
fn check_addresses() {
    assert!(check_address(
        "https://a.example/p",
        "https://a.example/challenge?r=1"
    ));
    assert!(check_address(
        "https://www.google.com/search?q=x",
        "https://www.google.com/sorry/index?continue=https://www.google.com/search"
    ));
    assert!(check_address(
        "https://a.example/p",
        "https://a.example/areyouhuman"
    ));
    assert!(check_address(
        "https://a.example/p",
        "https://a.example/verify.html"
    ));
    assert!(!check_address(
        "https://a.example/p",
        "https://a.example/human-verification-guide"
    ));
    assert!(!check_address(
        "https://a.example/captcha",
        "https://a.example/captcha"
    ));
    // Kept on the page with the way back and a check named outright.
    assert!(check_address(
        "https://a.example/captcha",
        "https://a.example/captcha?back=https://a.example/x"
    ));
    assert!(!check_address("https://a.example/p", "https://a.example/q"));
}

#[test]
fn a_way_back_to_the_page_asked() {
    use super::way_back;
    let asked = "https://social.example/someone/";
    // Its path on its site, or the address itself, encoded or not.
    assert!(way_back(
        asked,
        "https://social.example/accounts/login/?next=/someone/"
    ));
    assert!(way_back(
        asked,
        "https://social.example/accounts/login/?next=https%3A%2F%2Fsocial.example%2Fsomeone"
    ));
    assert!(way_back(
        asked,
        "https://accounts.example/signin?continue=https://social.example/someone/"
    ));
    // Another page, a word that is no address, an address of another host, or kept on the page
    // asked.
    assert!(!way_back(
        asked,
        "https://social.example/accounts/login/?next=/another/"
    ));
    assert!(!way_back(
        asked,
        "https://social.example/accounts/login/?next=someone"
    ));
    assert!(!way_back(
        asked,
        "https://social.example/accounts/login/?next=//evil.example/someone/"
    ));
    assert!(!way_back(
        asked,
        "https://social.example/accounts/login/"
    ));
    assert!(!way_back(
        asked,
        "https://social.example/someone/?next=/someone/"
    ));
}
