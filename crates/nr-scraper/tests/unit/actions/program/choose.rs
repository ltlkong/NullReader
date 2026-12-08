use super::*;

fn opts(list: &[(&str, &str, &str)]) -> Vec<Opt> {
    list.iter()
        .map(|(v, t, l)| (v.to_string(), t.to_string(), l.to_string()))
        .collect()
}

#[test]
fn the_code_as_the_value_then_the_country_as_region() {
    let o = opts(&[
        ("", "Choose", ""),
        ("de-AT", "Österreich", ""),
        ("de-DE", "Deutschland", ""),
        ("us", "United States", "en-US"),
        ("FR", "France", "fr-BE"),
        ("be", "Belgique", ""),
    ]);
    assert_eq!(
        choose(&o, Country::from_static("DE")),
        Some("de-DE"),
        "the region, not the language"
    );
    assert_eq!(choose(&o, Country::from_static("AT")), Some("de-AT"));
    assert_eq!(
        choose(&o, Country::from_static("US")),
        Some("us"),
        "by its language's region"
    );
    assert_eq!(
        choose(&o, Country::from_static("FR")),
        Some("FR"),
        "the value itself"
    );
    assert_eq!(
        choose(&o, Country::from_static("BE")),
        Some("FR"),
        "a value in another case is no code"
    );
    assert_eq!(choose(&o, Country::from_static("GB")), None);
}
