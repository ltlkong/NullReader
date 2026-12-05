use super::*;

#[test]
fn names_are_lowercase_letters_digits_dashes_and_underscores() {
    for ok in ["a", "light-a", "doc_a", "h2", "x-1_y"] {
        assert!(check("test", ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "Light",
        "a b",
        "a/b",
        "a.b",
        "é",
        &"a".repeat(MAX_LEN + 1),
    ] {
        assert!(check("test", bad).is_err(), "{bad:?}");
    }
    let err = check("format", "Md").unwrap_err();
    assert!(err.contains("format name `Md`"), "{err}");
    for ok in ["a", "x-1_y"] {
        assert!(is_valid(ok));
    }
    assert!(!is_valid("") && !is_valid("A") && !is_valid("a.b"));
}
