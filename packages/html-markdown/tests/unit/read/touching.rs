//! Spaces between elements that touch in the HTML but stand apart on the page.

use crate::support::markdown;

#[test]
fn touching_links_are_set_apart() {
    assert_eq!(
        markdown("<nav><a href=\"/1\">One</a><a href=\"/2\">Two</a></nav>"),
        "[One](https://example.com/1) [Two](https://example.com/2)"
    );
}

#[test]
fn touching_links_in_wrappers_are_set_apart() {
    assert_eq!(
        markdown("<p><span><a href=\"/1\">1</a></span><b><a href=\"/2\">2</a></b></p>"),
        "[1](https://example.com/1) **[2](https://example.com/2)**"
    );
}

/// Set apart, two controls side by side are parted (controls.rs).
#[test]
fn touching_buttons_are_set_apart() {
    assert_eq!(
        markdown("<div><button>Buy</button><button>Sell</button></div>"),
        "Buy · Sell"
    );
}

#[test]
fn touching_images_are_set_apart() {
    assert_eq!(
        markdown("<p><img src=\"a.png\" alt=\"A\"><img src=\"b.png\" alt=\"B\"></p>"),
        "![A](https://example.com/dir/a.png) ![B](https://example.com/dir/b.png)"
    );
}

#[test]
fn touching_keys_are_set_apart() {
    assert_eq!(
        markdown("<p>Press <kbd>Ctrl</kbd><kbd>C</kbd>.</p>"),
        "Press Ctrl C."
    );
}

#[test]
fn a_date_and_a_word_touching_are_set_apart() {
    assert_eq!(
        markdown("<p><time>Monday</time><span>news</span></p>"),
        "Monday news"
    );
}

#[test]
fn a_piece_and_text_touching_stay_together() {
    assert_eq!(
        markdown("<p><a href=\"/x\">link</a>s and <kbd>K</kbd>ey</p>"),
        "[link](https://example.com/x)s and Key"
    );
}

#[test]
fn punctuation_stays_where_it_is() {
    assert_eq!(
        markdown("<p><a href=\"/x\">Home</a><span>/</span><a href=\"/y\">Docs</a></p>"),
        "[Home](https://example.com/x)/[Docs](https://example.com/y)"
    );
}

#[test]
fn a_superscript_or_subscript_belongs_to_the_word_before_it() {
    assert_eq!(
        markdown("<p><a href=\"/n\">Note</a><sup>1</sup> and H<sub>2</sub>O</p>"),
        "[Note](https://example.com/n)<sup>1</sup> and H<sub>2</sub>O"
    );
}

#[test]
fn words_that_start_anew_are_set_apart() {
    assert_eq!(
        markdown("<div><span>Customer review</span><span>A fun project!</span></div>"),
        "Customer review A fun project!"
    );
}

#[test]
fn a_word_split_over_elements_stays_one() {
    assert_eq!(
        markdown("<p><span>You</span><span>Tube</span></p>"),
        "YouTube"
    );
}

#[test]
fn a_price_after_words_is_set_apart() {
    assert_eq!(
        markdown("<p><span>Sale price</span><span>$230.30</span></p>"),
        "Sale price $230.30"
    );
}

#[test]
fn words_in_code_are_never_parted() {
    assert_eq!(
        markdown("<code><span>getValue</span><span>For This</span></code>"),
        "`getValueFor This`"
    );
}

#[test]
fn no_space_is_made_in_writing_set_without_spaces() {
    assert_eq!(
        markdown(
            "<p>请点击<a href=\"/x\">这里</a>继续。<a href=\"/a\">首页</a><span>新闻</span></p>"
        ),
        "请点击[这里](https://example.com/x)继续。[首页](https://example.com/a)新闻"
    );
}

#[test]
fn an_element_that_shows_nothing_is_not_set_apart() {
    assert_eq!(
        markdown("<p><a href=\"/x\">Home</a><span></span>s</p>"),
        "[Home](https://example.com/x)s"
    );
}

#[test]
fn what_is_hidden_between_two_pieces_does_not_part_them_less() {
    assert_eq!(
        markdown("<p><a href=\"/1\">One</a><span hidden>x</span><a href=\"/2\">Two</a></p>"),
        "[One](https://example.com/1) [Two](https://example.com/2)"
    );
}
