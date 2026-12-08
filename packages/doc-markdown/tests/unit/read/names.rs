//! Names a page holds clipped away from sight, for screen readers.

use crate::support::{fixture, markdown};

const CLIPPED: &str = "<style>.reader { position: absolute; width: 1px; height: 1px; \
                       overflow: hidden; clip: rect(0, 0, 0, 0); }</style>";

/// A star rating drawn as a picture says its rating in words clipped away.
#[test]
fn an_icon_is_written_by_its_clipped_name() {
    assert_eq!(
        markdown(&format!(
            "{CLIPPED}<div><span class=\"stars\"><span class=\"reader\">4.5 out of 5 stars</span></span>\
             <span>6</span></div>"
        )),
        "4.5 out of 5 stars 6"
    );
}

/// Words clipped away beside drawn words, in a control, or kept from screen readers too, name no
/// icon.
#[test]
fn clipped_words_that_name_no_icon_are_not_written() {
    assert_eq!(
        markdown(&format!(
            "{CLIPPED}<p>Now $5 <span class=\"reader\">current price Now $5</span></p>"
        )),
        "Now $5"
    );
    assert_eq!(
        markdown(&format!(
            "{CLIPPED}<p>Vote <button><span><span class=\"reader\">Upvote</span></span></button></p>"
        )),
        "Vote"
    );
    assert_eq!(
        markdown(&format!(
            "{CLIPPED}<p>A <span><span class=\"reader\" aria-hidden=\"true\">B</span></span> C</p>"
        )),
        "A C"
    );
}

/// A link laid over a card goes on the card words its name repeats, else is written with its name.
#[test]
fn a_link_stretched_over_a_card_goes_on_its_title() {
    let written = fixture(
        "local.test-stretched-links.html",
        "https://local.test/stretched-links",
    );
    for part in [
        "[Steel kettle, 1.7 litres](https://local.test/kettle)",
        "Sale\n\n[Brass lamp with linen shade](https://local.test/lamp)",
        "[Wool rug](https://local.test/rug)",
        "[Gift card for any amount](https://local.test/gift)\n\nGift cards",
        "[Clay teapot](https://local.test/teapot-tile)\n\n## [Clay teapot](https://local.test/teapot)",
        "[Clay pot](https://local.test/pot)\n",
        "## [Enamel mug](https://local.test/mug)\n\nEnamel mug",
        "[Open quick view](https://local.test/quick-view)\n\nLinen towel",
        "[Glass vase](https://local.test/vase-tile)\n\n[Glass vase](https://local.test/vase)",
        "[Oak chair, Pine table](https://local.test/set)\n\n- Oak chair,\n- Pine table",
        "[Copper bowl](https://local.test/bowl)\n\nHammered by hand.",
    ] {
        assert!(written.contains(part), "{part:?} in:\n{written}");
    }
    for part in [
        "[Sale]",
        "[Gift cards]",
        "Open the cart",
        "pot) Clay pot",
        "[Copper]",
    ] {
        assert!(!written.contains(part), "{part:?} not in:\n{written}");
    }
}

/// A shop's search: each product's only link laid over its card, its rating an icon named by
/// clipped words.
#[test]
fn a_shops_products_are_linked_by_their_titles() {
    let written = fixture(
        "local.test-product-links.html",
        "https://shop.local.test/en/search?q=minipc",
    );
    for part in [
        "[Example Mini Desktop Computer X4 Chip | 10-Core CPU, 10-Core GPU, 16GB Memory, \
         512GB SSD, Gigabit Ethernet, Quiet Fan](https://shop.local.test/en/p/\
         Example-Mini-Desktop-Computer-X4-Chip/P1001?classType=REGULAR&from=/search)",
        "[Restored Example Mini with X1 Chip (8GB RAM, 512GB SSD Storage) - Silver - \
         Refurbished Fair](https://shop.local.test/en/p/\
         Restored-Example-Mini-X1-Chip/P1002?classType=REGULAR&from=/search)",
        "4.5 out of 5 stars 6",
    ] {
        assert!(written.contains(part), "{part:?} in:\n{written}");
    }
}
