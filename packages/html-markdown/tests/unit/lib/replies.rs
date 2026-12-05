//! Replies: a comment's replies written as a list nested under it, two alike by their run and one
//! alone by HTML's own rule that an article in another article's content is a comment on it.

use crate::support::{fixture, markdown};

/// A forum's post page: each reply is an article inside its comment's article and becomes a list
/// item under it.
#[test]
fn a_reply_alone_under_its_comment_is_nested_under_it() {
    let written = fixture(
        "local.test-lone-replies.html",
        "https://forum.local.test/f/example/comments/p1/first_internship/",
    );
    for part in [
        "\n  Ask for referrals\\\n  Reply\n  - [![u/oakleaf\\_ avatar]",
        "\n    Good tip. Noted\\\n    Reply\n- [![u/pinecone\\_ avatar]",
        "\n  finding the first internship is usually the slowest part of the whole search\\\n  Reply\n  - [Some_Reader_9](",
        "\n    when does the worry stop😭\\\n    Reply\n    - [Wrenfield](",
        "\n      In a year or two, when hiring picks up\\\n",
    ] {
        assert!(written.contains(part), "{part:?} in:\n{written}");
    }
    for part in [
        "\n  [Some_Reader_9]",
        "\n  [Wrenfield]",
        "\n  [oakleaf\\_]",
    ] {
        assert!(!written.contains(part), "{part:?} in:\n{written}");
    }
}

/// The comment.
fn comment(name: &str, replies: &str) -> String {
    format!(
        "<article class=\"comment\"><p><a href=\"/u/{name}\">{name}</a></p>\
         <p>{name} writes a comment long enough to stand alone.</p>{replies}</article>"
    )
}

/// A reply.
fn reply(name: &str) -> String {
    format!(
        "<article class=\"comment\"><p><a href=\"/u/{name}\">{name}</a></p>\
         <p>{name} answers with a full sentence of their own.</p></article>"
    )
}

/// With a lone reply: two alike replies are a nested list and other blocks stay paragraphs.
#[test]
fn replies_of_a_comment_are_a_nested_list() {
    let two = format!(
        "<div>{}{}</div><div><p>One note.</p><p>Another note.</p></div>",
        reply("bea"),
        reply("cam")
    );
    let one = format!("<div>{}</div>", reply("fay"));
    let written = markdown(&format!(
        "<section>{}{}{}</section>",
        comment("ada", &two),
        comment("dee", &one),
        comment("eve", "")
    ));
    assert_eq!(
        written,
        "- [ada](https://example.com/u/ada)\\\n  ada writes a comment long enough to stand alone.\n  \
         - [bea](https://example.com/u/bea)\\\n    bea answers with a full sentence of their own.\n  \
         - [cam](https://example.com/u/cam)\\\n    cam answers with a full sentence of their own.\n\n  \
         One note.\\\n  Another note.\n\
         - [dee](https://example.com/u/dee)\\\n  dee writes a comment long enough to stand alone.\n  \
         - [fay](https://example.com/u/fay)\\\n    fay answers with a full sentence of their own.\n\
         - [eve](https://example.com/u/eve)\\\n  eve writes a comment long enough to stand alone."
    );
}

/// An article in an article that is no item of a list is written as it stands: no list starts
/// there.
#[test]
fn an_article_in_an_article_of_no_list_stays_as_it_stands() {
    let written = markdown(&format!(
        "<article><h1>A post</h1><p>The post says what it says in a sentence.</p>{}</article>",
        reply("bea")
    ));
    assert!(!written.contains("- "), "{written}");
}

/// A grid's cells, each holding a box of their own tag and class, hold no article: nothing is
/// nested.
#[test]
fn a_box_like_its_card_but_no_article_is_not_nested() {
    let card = |n: u32| {
        format!(
            "<div class=\"col\"><div><a href=\"/c{n}\">Card {n}</a></div>\
             <div class=\"col\"><div>Departure {n}</div><div>Return {n}</div></div></div>"
        )
    };
    let written = markdown(&format!(
        "<div class=\"row\">{}{}{}</div>",
        card(1),
        card(2),
        card(3)
    ));
    assert!(!written.contains("  - "), "{written}");
}
