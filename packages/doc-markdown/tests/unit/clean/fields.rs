//! The label of an empty field one types in, standing alone, is left out.

use crate::support::markdown;

/// A news site's `Search:` before its search box is left out.
#[test]
fn a_fields_label_is_left_out_with_the_field_not_one_naming_a_field_holding_words() {
    let written = markdown(
        "<p>A page of words.</p>\
         <form action=\"/search\">Search: <input type=\"text\" name=\"q\"></form>\
         <label for=\"embed\">Embed</label> <input id=\"embed\" type=\"text\" \
         value=\"&lt;iframe src=&quot;/player&quot;&gt;\">",
    );
    assert!(!written.contains("Search:"), "{written}");
    assert!(written.contains("Embed"), "{written}");
}

#[test]
fn a_label_naming_an_empty_field_it_holds_or_names_by_its_id_is_left_out() {
    assert_eq!(
        markdown(
            "<p>Join us</p><div><label for=\"mail\">Email address</label>\
             <input id=\"mail\" type=\"email\"></div>\
             <label>Your note <textarea>  </textarea></label><button>Send</button>"
        ),
        "Join us\n\nSend"
    );
}

#[test]
fn a_label_with_a_link_long_words_or_no_field_to_name_is_written() {
    assert_eq!(
        markdown(
            "<label><input type=\"text\"> I agree to the <a href=\"/terms\">terms</a></label>"
        ),
        "I agree to the [terms](https://example.com/terms)"
    );
    assert_eq!(
        markdown(
            "<label><input type=\"search\"> Search the catalogue of the whole library by any word</label>"
        ),
        "Search the catalogue of the whole library by any word"
    );
    assert_eq!(
        markdown("<label><input type=\"checkbox\"> Remember me</label>"),
        "Remember me"
    );
    assert_eq!(
        markdown("<form>Search <input type=\"text\"></form>"),
        "Search"
    );
}
