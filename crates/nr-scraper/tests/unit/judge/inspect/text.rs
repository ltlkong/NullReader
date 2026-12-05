use super::*;

#[test]
fn decodes_the_references_pages_write() {
    assert_eq!(decode("plain"), "plain");
    assert_eq!(
        decode("You&rsquo;re &amp; &#39;we&#x27; &lt;b&gt;&nbsp;x"),
        "You\u{2019}re & 'we' <b>\u{a0}x"
    );
    assert_eq!(
        decode("caf&eacute; &uuml;ber &hearts;"),
        "caf\u{e9} \u{fc}ber \u{2665}"
    );
    // Legacy names may lack their `;` in text; others may not.
    assert_eq!(
        decode("a & b &unknown; &amp &hearts"),
        "a & b &unknown; & &hearts"
    );
    // The standard's replacements for NUL; a malformed number stays.
    assert_eq!(decode("&#0; &#xZZ;"), "\u{fffd} &#xZZ;");
}

#[test]
fn decodes_attributes_as_attributes() {
    assert_eq!(decode_attribute("/a.js?x=1&amp;y=2"), "/a.js?x=1&y=2");
    assert_eq!(decode_attribute("/p?a=1&copy=2"), "/p?a=1&copy=2");
    assert_eq!(decode_attribute("&copy 2026"), "\u{a9} 2026");
}

#[test]
fn a_non_breaking_space_is_white_space_to_squeeze() {
    assert_eq!(
        squeeze(&decode("Just&nbsp;&nbsp;a moment"), 100),
        "Just a moment"
    );
}

#[test]
fn markup_written_as_text_says_its_text() {
    assert_eq!(
        squeeze(
            &text_of_markup("<p>Please <b>enable</b> JavaScript</p><!-- a > b -->."),
            100
        ),
        "Please enable JavaScript ."
    );
    // What an attribute holds is not said.
    assert_eq!(
        squeeze(
            &text_of_markup("<img alt='JavaScript > needed' src=a><iframe src=\"b\"></iframe>"),
            100
        ),
        ""
    );
    assert_eq!(text_of_markup("1 < 2 <b"), "1 < 2  ");
}

#[test]
fn squeezes_and_bounds() {
    assert_eq!(squeeze("  Just \n a\tmoment...  ", 100), "Just a moment...");
    assert_eq!(squeeze("abc def", 5), "abc d");
    assert_eq!(squeeze("abc def", 3), "abc");
    assert_eq!(squeeze("   ", 3), "");
    assert_eq!(bounded("héllo", 2), "hé");
    let mut buf = String::from("ab");
    push_bounded(&mut buf, "cé", 4);
    assert_eq!(buf, "abc");
}
