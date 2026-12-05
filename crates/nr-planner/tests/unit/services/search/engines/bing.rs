//! Bing's result page: its address at an offset, and its redirect read as the address it leads to.

use super::*;

#[test]
fn its_page_at_an_offset_names_its_first_result_from_one() {
    assert_eq!(
        page_url("rust lang", 0),
        "https://www.bing.com/search?q=rust+lang&first=1"
    );
    assert_eq!(
        page_url("a&b", 10),
        "https://www.bing.com/search?q=a%26b&first=11"
    );
}

#[test]
fn its_redirect_is_read_as_its_target() {
    // As the page writes its first two results' links.
    let first = "https://www.bing.com/ck/a?!&&p=2891d15eb2f37aa8JmltdHM9MTc5NjM0MjQwMA&ptn=3\
                 &ver=2&hsh=4&fclid=1fefaad6-8709-642d-3466-b2f386e265a0\
                 &u=a1aHR0cHM6Ly9ydXN0LWxhbmcub3JnLw&ntb=1";
    assert_eq!(target(first).as_deref(), Some("https://rust-lang.org/"));
    let second = "https://www.bing.com/ck/a?!&&p=5e07&ptn=3&ver=2\
                  &u=a1aHR0cHM6Ly9lbi53aWtpcGVkaWEub3JnL3dpa2kvUnVzdF8ocHJvZ3JhbW1pbmdfbGFuZ3VhZ2Up&ntb=1";
    assert_eq!(
        target(second).as_deref(),
        Some("https://en.wikipedia.org/wiki/Rust_(programming_language)")
    );
    // A link to its target itself is that target.
    assert_eq!(
        target("https://example.com/a?b=1").as_deref(),
        Some("https://example.com/a?b=1")
    );
}

#[test]
fn a_link_that_leads_to_no_web_page_is_none() {
    for href in [
        "/search?q=more",
        "javascript:void(0)",
        "https://www.bing.com/ck/a?!&&p=1&ntb=1",
        "https://www.bing.com/ck/a?u=b1aHR0cHM6Ly9ydXN0LWxhbmcub3JnLw",
        "https://www.bing.com/ck/a?u=a1%%%",
        // `ftp://example.com/`, encoded.
        "https://www.bing.com/ck/a?u=a1ZnRwOi8vZXhhbXBsZS5jb20v",
    ] {
        assert_eq!(target(href), None, "{href}");
    }
}
