//! `DuckDuckGo`'s page without scripts.

use super::*;

#[test]
fn its_first_page_names_the_query_alone() {
    assert_eq!(
        first_url("rust lang"),
        "https://html.duckduckgo.com/html/?q=rust+lang"
    );
}

#[test]
fn the_page_after_is_asked_with_its_next_forms_fields_as_searxng_sends_them() {
    // As the first page's Next form names them.
    let form = Form::from([
        (S.to_owned(), "10".to_owned()),
        (DC.to_owned(), "11".to_owned()),
        (
            VQD.to_owned(),
            "4-225216158269070719960962868133309837309".to_owned(),
        ),
    ]);
    assert_eq!(
        next("rust programming", 10, &form),
        Ok(Next {
            offset: 10,
            url: "https://html.duckduckgo.com/html/?q=rust+programming&s=10&nextParams=&v=l\
                  &o=json&dc=11&api=d.js&vqd=4-225216158269070719960962868133309837309&kl=wt-wt"
                .to_owned()
        })
    );
    // Its offset is the form's, whatever the page sizes say.
    let form = Form::from([
        (S.to_owned(), "25".to_owned()),
        (VQD.to_owned(), "4-1".to_owned()),
    ]);
    let after = next("rust", 25, &form).unwrap();
    assert_eq!(after.offset, 25);
    assert!(
        after.url.contains("&s=25&") && after.url.contains("&dc=26&"),
        "{}",
        after.url
    );
}

#[test]
fn a_page_with_no_next_form_or_none_with_its_vqd_is_the_last() {
    assert!(next("rust", 10, &Form::new()).is_err());
    let no_vqd = Form::from([(S.to_owned(), "10".to_owned())]);
    assert!(next("rust", 10, &no_vqd).is_err());
    let not_an_offset = Form::from([
        (S.to_owned(), "next".to_owned()),
        (VQD.to_owned(), "4-1".to_owned()),
    ]);
    assert!(next("rust", 10, &not_an_offset).is_err());
}

#[test]
fn its_next_form_is_read_by_its_button() {
    let fields = form();
    assert_eq!(
        fields.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        [S, DC, VQD]
    );
    for (_, xpath) in &fields {
        assert!(
            xpath.contains("@value='Next'") && xpath.contains("nav-link"),
            "{xpath}"
        );
    }
}

#[test]
fn its_redirect_is_read_as_its_target() {
    // As the page writes its first result's link.
    let href = "//duckduckgo.com/l/?uddg=https%3A%2F%2Frust%2Dlang.org%2F\
                &rut=82ffd1c4c8136ae12c30f92f05e347a5e65016eaf7897413f71544865e757091";
    assert_eq!(target(href).as_deref(), Some("https://rust-lang.org/"));
    let href = "//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FRust_(programming_language)&rut=1";
    assert_eq!(
        target(href).as_deref(),
        Some("https://en.wikipedia.org/wiki/Rust_(programming_language)")
    );
    assert_eq!(
        target("https://example.com/").as_deref(),
        Some("https://example.com/")
    );
}

#[test]
fn a_redirect_that_leads_to_no_web_page_is_none() {
    for href in [
        "//duckduckgo.com/l/?rut=1",
        "//duckduckgo.com/l/?uddg=mailto%3Aa%40example.com",
        "//duckduckgo.com/l/?uddg=not%20an%20address",
    ] {
        assert_eq!(target(href), None, "{href}");
    }
}
