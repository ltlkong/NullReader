//! Prices a page draws across pieces of its words are written as a reader says them.

use crate::support::{fixture, markdown};

/// A currency sign and amount in their own marks, cents in the text after.
#[test]
fn a_price_across_marks_is_one_word() {
    let written = fixture(
        "local.test-inline-blocks.html",
        "https://local.test/inline-blocks",
    );
    assert!(
        written.contains("Price $12.99 and (parenthesised) words."),
        "{written}"
    );
}

/// A shop price drawn as sign, amount and raised cents, each its own box.
#[test]
fn raised_cents_take_their_point() {
    let written = fixture(
        "local.test-product-links.html",
        "https://shop.local.test/en/search?q=minipc",
    );
    for part in ["Now$1,439.97", "$699.99"] {
        assert!(written.contains(part), "{part:?} in:\n{written}");
    }
}

/// Cents the page tells apart with no point shown.
#[test]
fn cents_told_apart_are_written_after_their_point() {
    assert_eq!(
        markdown("<p>Only $19<sup>99</sup> today</p>"),
        "Only $19.99 today"
    );
    assert_eq!(
        markdown(
            "<p><span style=\"font-size: 20px\">$5</span><span style=\"font-size: 12px\">49</span></p>"
        ),
        "$5.49"
    );
    assert_eq!(
        markdown("<p><span>$1,299<span style=\"display: none\">.</span></span><span>00</span></p>"),
        "$1,299.00"
    );
    assert_eq!(markdown("<p>€<b>1.299</b><sup>50</sup></p>"), "€1.299,50");
}

/// Digits with no currency sign before them, a price written after its amount, and cents drawn as
/// the amount is are read as they are.
#[test]
fn what_is_no_price_is_read_as_it_is() {
    assert_eq!(
        markdown("<p>In 1990<sup>23</sup></p>"),
        "In 1990<sup>23</sup>"
    );
    assert_eq!(markdown("<p>12,99 <b>€</b></p>"), "12,99 **€**");
    assert_eq!(markdown("<p><span>$5</span> <span>49</span></p>"), "$5 49");
}
