use super::*;

#[test]
fn names_by_class_id_custom_tag_and_symbol() {
    let patterns = [
        Regex::new("(?i)skeleton|shimmer").unwrap(),
        Regex::new("(?i)loading|spinner").unwrap(),
    ];
    let any = Regex::new("(?i)skeleton|shimmer|loading|spinner").unwrap();
    let mut named = Named::default();
    let mut counts = [0, 0];
    for (tag, class, id, symbol) in [
        ("div", Some("card Skeleton--text"), None, None),
        ("div", Some("card Skeleton--text"), None, None),
        ("div", Some("card"), Some("loading-more"), None),
        ("x-spinner", None, None, None),
        ("spinner", None, None, None),
        ("use", None, None, Some("/icons.svg#spinner")),
        ("use", None, None, Some("/spinner.svg#x")),
        ("p", Some("shimmer loading"), None, None),
    ] {
        named
            .of(&patterns, Some(&any), tag, class, id, symbol)
            .count(&mut counts);
    }
    assert_eq!(counts, [3, 4]);
}
