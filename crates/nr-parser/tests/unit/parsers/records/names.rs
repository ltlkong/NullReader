use super::*;

#[test]
fn slugs() {
    assert_eq!(
        slug_name("Unit Price (€)", 40).as_deref(),
        Some("unit_price_eur")
    );
    assert_eq!(slug_name("Größe", 40).as_deref(), Some("grosse"));
    assert_eq!(slug_name(" -- ", 40), None);
    // Cut at `most` characters, a separator left at the cut's end taken off.
    assert_eq!(slug_name("Unit Price", 6).as_deref(), Some("unit_p"));
    assert_eq!(slug_name("Unit Price", 5).as_deref(), Some("unit"));
}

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
