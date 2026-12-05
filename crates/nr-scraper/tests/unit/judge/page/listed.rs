use super::*;

#[test]
fn a_list_the_data_names_and_the_text_does_not_show() {
    let items: Vec<String> = (0..8)
        .map(|n| format!(r#"{{"name":"Blue enamel mug number{n} large","price":{n}}}"#))
        .collect();
    let json = format!(r#"{{"itemListElement":[{}]}}"#, items.join(","));
    let shown = "Blue enamel mug number0 large and Blue enamel mug number1 large";
    assert_eq!(unshown_listed(std::slice::from_ref(&json), shown, 3.0), 6.0);
    assert_eq!(unshown_listed(&[json], shown, 4.0), 0.0);
}

#[test]
fn a_list_of_ids_the_page_draws_a_few_of() {
    let ids: Vec<String> = (0..40).map(|n| format!("\"listing-{n:04}\"")).collect();
    let json = format!(r#"{{"ids":[{}]}}"#, ids.join(","));
    let drawn = || (0..3).map(|n| format!("listing-{n:04}")).collect();
    assert_eq!(
        undrawn_listed_ids(std::slice::from_ref(&json), drawn, 1.0),
        37.0
    );
    assert_eq!(undrawn_listed_ids(&[json], HashSet::new, 1.0), 0.0);
}
