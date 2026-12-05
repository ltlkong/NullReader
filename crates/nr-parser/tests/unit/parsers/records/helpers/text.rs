use super::*;

#[test]
fn collapses_and_trims() {
    assert_eq!(collapse("  a \n\t b\u{00A0} c\u{200B}d  "), "a b cd");
}

#[test]
fn expands_shortened_titles() {
    assert_eq!(
        expand_ellipsis("A Light in the ...", Some("A Light in the Attic")).as_deref(),
        Some("A Light in the Attic")
    );
    assert_eq!(expand_ellipsis("Complete", Some("Complete title")), None);
    assert_eq!(expand_ellipsis("Other ...", Some("Unrelated")), None);
}
