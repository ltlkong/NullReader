use super::*;

#[test]
fn words_and_prose() {
    assert_eq!(words("Hello, wörld 42!"), ["hello", "wörld", "42"]);
    assert_eq!(distinct_words("a b A"), 2);
    assert_eq!(words_not_in("the red fox", "a RED hen"), "the fox");
    assert_eq!(
        prose_words("three plain words"),
        ["three", "plain", "words"]
    );
    assert!(prose_words("two words").is_empty());
    assert!(prose_words("a = b and c").is_empty());
    assert!(prose_words("see https://a.example now ok").is_empty());
    assert_eq!(
        json_prose(r#"{"a":["One long sentence here", 4], "b":{"c":"x"}}"#),
        ["one", "long", "sentence", "here"]
    );
    assert!(json_prose("{not json").is_empty());
}

#[test]
fn literals_of_code() {
    let code = "// 'not this one'\nvar a = 'It\\'s a fine day'; /* \"nor this\" */ x(`one ${y} two three four`); b = \"open";
    assert_eq!(
        string_literals(code),
        ["It's a fine day", "one ", " two three four"]
    );
    assert_eq!(
        script_prose(code),
        ["it", "s", "a", "fine", "day", "two", "three", "four"]
    );
    assert!(most_prose_words(code) >= script_prose(code).len());
}

#[test]
fn squeezed_and_counted() {
    assert_eq!(squeeze("  a \n\t b\u{a0}c "), "a b c");
    assert_eq!(characters("  héllo  "), 5);
    assert_eq!(characters("\u{1F600}"), 2);
}
