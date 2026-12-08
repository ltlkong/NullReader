use super::*;
use nr_shared::model::Country;

fn parse_text(text: &str) -> anyhow::Result<Option<Vec<ProxySeed>>> {
    parse(Path::new("seed/proxies.yaml"), text)
}

#[test]
fn example_file_parses_and_validates() {
    let seeds = parse_text(include_str!("../../../../../../seed/proxies.example.yaml"))
        .unwrap()
        .unwrap();
    let kinds: Vec<_> = seeds.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, [ProxyKind::Isp, ProxyKind::Rotating]);
    assert_eq!(seeds[0].group.as_deref(), Some("example-isp-us"));
    assert_eq!(seeds[1].group, None);
}

#[test]
fn reads_the_fields_of_the_proxy_api() {
    let seeds = parse_text(
        "- id: res-us\n  kind: rotating\n  url: http://u-{session}:p@gw.example:7000\n  market: US\n  sticky_ms: 600000\n- id: isp-1\n  kind: isp\n  url: http://u:p@203.0.113.7:8080\n",
    )
    .unwrap()
    .unwrap();
    assert_eq!(seeds[0].sticky_ms, Some(600_000));
    assert_eq!(seeds[0].market.as_ref().map(Country::as_str), Some("US"));
    assert_eq!(seeds[1].market, None);
    assert_eq!(seeds[1].group, None);
}

#[test]
fn reads_and_checks_a_seeds_group() {
    let seeds = parse_text(
        "- id: isp-1\n  kind: isp\n  url: http://u:p@203.0.113.7:8080\n  group: prov-us\n",
    )
    .unwrap()
    .unwrap();
    assert_eq!(seeds[0].group.as_deref(), Some("prov-us"));
    let err = parse_text("- id: isp-1\n  kind: isp\n  url: http://h:1\n  group: 'a b'\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("item 1") && err.contains("group"), "{err}");
}

#[test]
fn empty_or_comment_only_file_loads_nothing() {
    assert!(parse_text("").unwrap().is_none());
    assert!(parse_text("# only comments\n").unwrap().is_none());
    assert!(parse_text("[]\n").unwrap().is_none());
}

#[test]
fn rejects_the_local_seed() {
    let err = parse_text("- id: local\n  kind: local\n").unwrap_err();
    assert_eq!(
        err.to_string(),
        "seed/proxies.yaml: item 1 (id \"local\"): the `local` seed is built in and cannot be defined in the seed file"
    );
    let err = parse_text("- id: home\n  kind: local\n").unwrap_err();
    assert!(err.to_string().contains("item 1 (id \"home\")"), "{err}");
}

#[test]
fn rejects_invalid_items_naming_them() {
    let ok = "- id: isp-1\n  kind: isp\n  url: http://h:1\n";
    let cases = [
        (
            "- id: r\n  kind: rotating\n  url: http://gw:1\n",
            "{session}",
        ),
        ("- id: i\n  kind: isp\n", "url is required"),
        (
            "- id: a/b\n  kind: isp\n  url: http://h:1\n",
            "letters, digits",
        ),
        (
            "- id: i\n  kind: isp\n  url: 'http://h:port'\n",
            "not a valid proxy url",
        ),
        ("- id: isp-1\n  kind: isp\n  url: http://h:2\n", "same id"),
    ];
    for (item, reason) in cases {
        let err = parse_text(&format!("{ok}{item}")).unwrap_err().to_string();
        assert!(err.starts_with("seed/proxies.yaml: item 2 "), "{err}");
        assert!(err.contains(reason), "{err}");
    }
    let err = parse_text("- id: x\n  kind: vpn\n")
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with("seed/proxies.yaml: ") && err.contains("vpn"),
        "{err}"
    );
}
