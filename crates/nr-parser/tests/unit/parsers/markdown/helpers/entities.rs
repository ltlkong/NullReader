use super::*;

#[test]
fn decodes_named_and_numeric() {
    assert_eq!(
        decode("a &amp; b &lt;c&gt; &#39;x&#x27; &nbsp;z"),
        "a & b <c> 'x' \u{a0}z"
    );
    assert_eq!(decode("AT&T &unknown; & alone"), "AT&T &unknown; & alone");
}

#[test]
fn decodes_named_entities_outside_the_common_few() {
    assert_eq!(
        decode("caf&eacute; &uuml;ber &szlig; &ntilde; &Omega; &hearts; &check;"),
        "caf\u{e9} \u{fc}ber \u{df} \u{f1} \u{3a9} \u{2665} \u{2713}"
    );
    // A name of the standard that stands for two characters.
    assert_eq!(decode("&NotEqualTilde;"), "\u{2242}\u{338}");
}

#[test]
fn decodes_numeric_references() {
    assert_eq!(
        decode("&#233; &#xE9; &#XE9; &#x1F600;"),
        "\u{e9} \u{e9} \u{e9} \u{1f600}"
    );
    // The standard maps C1 controls and NUL to other characters.
    assert_eq!(decode("&#x80; &#0;"), "\u{20ac} \u{fffd}");
}

#[test]
fn decodes_legacy_names_without_semicolon() {
    assert_eq!(
        decode("fish &amp chips &copy 2026 &eacute"),
        "fish & chips \u{a9} 2026 \u{e9}"
    );
    // Only the legacy names; a modern one needs its `;`.
    assert_eq!(decode("&hearts &check"), "&hearts &check");
}

#[test]
fn detects_split_entity() {
    assert_eq!(incomplete_tail("fish &am"), 3);
    assert_eq!(incomplete_tail("fish &amp; chips"), 0);
    assert_eq!(incomplete_tail("no entity"), 0);
}

#[test]
fn detects_split_long_name() {
    let tail = "&CounterClockwiseContourInteg";
    assert_eq!(incomplete_tail(&format!("x {tail}")), tail.len());
    assert_eq!(incomplete_tail("fish & chips"), 0);
}
