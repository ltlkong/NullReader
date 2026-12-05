use super::*;
use crate::judge::seed::Vendor;

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn items(yaml: &str) -> Vec<Intercept> {
    serde_saphyr::from_str(yaml).unwrap()
}

/// The seed's `items` (YAML) compiled, their selectors by the judge's CSS package.
fn compile(yaml: &str) -> Result<InterceptSeed, String> {
    InterceptSeed::compile(&items(yaml), crate::judge::tree::packages().css.as_ref())
}

/// An interception of `own` rules (YAML items), `lists` (each a list's text) and vendors (YAML).
fn interception(own: &str, lists: &[&str], vendors: &str) -> Interception {
    let seed = compile(own).unwrap();
    let texts: Vec<(String, String)> = lists
        .iter()
        .enumerate()
        .map(|(n, text)| (format!("https://lists.example/{n}.txt"), text.to_string()))
        .collect();
    let vendors: Vec<Vendor> = serde_saphyr::from_str(vendors).unwrap();
    Interception::new(
        &seed,
        &BlockLists::compile(&texts),
        Arc::new(Vendors::compile(&vendors).unwrap()),
    )
}

const PAGE: &str = "https://shop.example.com/p/1";

/// Named by a list's rule, to another site than the page's, or its own.
const LIST_OTHER: Listing = Listing::Named {
    own_rule: false,
    other_site: true,
};
const LIST_OWN_SITE: Listing = Listing::Named {
    own_rule: false,
    other_site: false,
};
/// Named by a rule of the seed's own, on the page's own site.
const OWN_RULE: Listing = Listing::Named {
    own_rule: true,
    other_site: false,
};

#[test]
fn a_lists_rule_names_a_request_and_whether_it_goes_to_another_site() {
    let i = interception(
        "[]",
        &["||tracker.example^\n||shop.example.com/ads/\n"],
        "[]",
    );
    let page = url(PAGE);
    let of = |u: &str, to| i.of(&url(u), Some(&page), to);
    assert_eq!(
        of("https://cdn.tracker.example/t.js", Destination::Script),
        LIST_OTHER
    );
    assert_eq!(
        of("https://tracker.example/s.css", Destination::Style),
        LIST_OTHER
    );
    assert_eq!(
        of("https://ads.tracker.example/f.html", Destination::Frame),
        LIST_OTHER
    );
    // The page's own site: named, as its own site's.
    assert_eq!(
        of("https://shop.example.com/ads/a.js", Destination::Script),
        LIST_OWN_SITE
    );
    assert_eq!(
        of("https://static.example.com/app.js", Destination::Script),
        Listing::Clear
    );
}

#[test]
fn a_rule_of_the_seeds_own_names_on_any_site() {
    let own = "- id: survey\n  rule: '/survey/embed.$script'\n  why: a survey\n";
    let i = interception(own, &[], "[]");
    let page = url(PAGE);
    assert_eq!(
        i.of(
            &url("https://shop.example.com/survey/embed.prod.js"),
            Some(&page),
            Destination::Script
        ),
        OWN_RULE
    );
    // Only the types it names.
    assert_eq!(
        i.of(
            &url("https://shop.example.com/survey/embed.css"),
            Some(&page),
            Destination::Style
        ),
        Listing::Clear
    );
}

#[test]
fn any_kind_is_named_and_a_vendors_is_told_first() {
    let own = "- id: sends\n  rule: '/clickstream-$xhr,ping'\n  why: sends\n";
    let i = interception(
        own,
        &["||ads.example^\n"],
        "- id: v\n  hosts: ['ads.example']\n",
    );
    let other = interception("[]", &["||ads.example^\n||px.example^\n"], "[]");
    let page = url(PAGE);
    let of = |i: &Interception, u: &str, to| i.of(&url(u), Some(&page), to);
    assert_eq!(
        of(
            &i,
            "https://shop.example.com/clickstream-send",
            Destination::Data
        ),
        OWN_RULE
    );
    assert_eq!(
        of(
            &i,
            "https://shop.example.com/clickstream-send",
            Destination::Ping
        ),
        OWN_RULE
    );
    assert_eq!(
        of(&i, "https://ads.example/x.js", Destination::Script),
        Listing::AntiBot
    );
    for to in [Destination::Document, Destination::Data, Destination::Image] {
        assert_eq!(
            of(&other, "https://ads.example/x", to),
            LIST_OTHER,
            "{to:?}"
        );
    }
    assert_eq!(
        of(&other, "https://px.example/x", Destination::Ping),
        LIST_OTHER
    );
}

#[test]
fn a_lists_exception_is_honoured_and_without_lists_nothing_is_named_by_one() {
    let i = interception("[]", &["||ads.example^\n@@||ads.example/ok/\n"], "[]");
    let page = url(PAGE);
    assert_eq!(
        i.of(
            &url("https://ads.example/ok/a.js"),
            Some(&page),
            Destination::Script
        ),
        Listing::Clear
    );
    let none = interception("[]", &[], "[]");
    assert!(!none.may_name(Destination::Script).rule);
    assert_eq!(
        none.of(
            &url("https://ads.example/a.js"),
            Some(&page),
            Destination::Script
        ),
        Listing::Clear
    );
    assert!(i.may_name(Destination::Script).rule);
}

#[test]
fn a_kind_no_rule_names_is_never_named() {
    // A rule of the seed's own names its types.
    let own = interception(
        "- id: a\n  rule: '||x.example^$script,stylesheet'\n  why: a test\n",
        &[],
        "[]",
    );
    let may = |to| own.may_name(to).rule;
    assert!(may(Destination::Script) && may(Destination::Style));
    assert!(!may(Destination::Font) && !may(Destination::Frame));
    // An exception blocks nothing; a list's rule naming no type names every one.
    let typed = interception("[]", &["@@||y.example^\n||x.example^$ping\n"], "[]");
    assert!(typed.may_name(Destination::Ping).rule && !typed.may_name(Destination::Script).rule);
    let any = interception("[]", &["||x.example^\n"], "[]");
    for to in [
        Destination::Frame,
        Destination::Script,
        Destination::Style,
        Destination::Font,
        Destination::Media,
        Destination::Ping,
        Destination::Other,
    ] {
        assert_eq!(
            any.may_name(to),
            MayName {
                rule: true,
                media: false
            },
            "{to:?}"
        );
    }
}

#[test]
fn a_lists_rule_naming_where_requests_go_compiles_and_holds() {
    // `$to=` names the sites requests go to.
    let lists = BlockLists::compile(&[(
        "https://lists.example/0.txt".to_string(),
        "/beacon.js$script,to=tracker.example|tracker.co.uk\n".to_string(),
    )]);
    assert!(lists.refused().is_empty(), "{:?}", lists.refused());
    let i = interception(
        "[]",
        &["/beacon.js$script,to=tracker.example|tracker.co.uk\n"],
        "[]",
    );
    let page = url(PAGE);
    let to = |u: &str| i.of(&url(u), Some(&page), Destination::Script);
    assert_eq!(to("https://cdn.tracker.example/beacon.js"), LIST_OTHER);
    assert_eq!(to("https://www.tracker.co.uk/beacon.js"), LIST_OTHER);
    assert_eq!(to("https://other.example/beacon.js"), Listing::Clear);
}

#[test]
fn an_item_is_a_typed_rule_with_why() {
    let bad = |yaml: &str| compile(yaml).unwrap_err();
    assert!(bad("- id: a\n  rule: '||x.example^$script'\n  why: ' '\n").contains("why"));
    // A rule says why; a list's address is no item's (the block lists are the worker's to
    // download).
    let read = |yaml: &str| serde_saphyr::from_str::<Vec<Intercept>>(yaml);
    assert!(read("- id: a\n  rule: '||x.example^$script'\n").is_err());
    assert!(read("- id: a\n  list: https://lists.example/a.txt\n").is_err());
    for (rule, says) in [
        ("||x.example^", "names no type"),
        ("@@||x.example^$script", "exception"),
        ("||x.example^$script,domain=a.example", "names the sites"),
        ("||x.example^$script,redirect=noopjs", "rewrites"),
        ("a b", "without spaces"),
        ("example.com##.ad", "not a request rule"),
    ] {
        let e = bad(&format!("- id: a\n  rule: '{rule}'\n  why: w\n"));
        assert!(e.contains(says), "{rule}: {e}");
    }
    compile("- id: b\n  rule: '/pb.js^$script'\n  why: w\n").unwrap();
}

#[test]
fn a_media_item_and_what_an_item_leaves_are_read_from_the_seed() {
    let own = "\
- id: player
  rule: '||video.example/s/player/*/base.js$script'
  why: a player
  leaves: '#player.skeleton'
- id: segments
  media: '||cdn.video.example/videoplayback$xhr,media'
  why: a video's segments
  leaves: '#movie_player'
- id: sends
  rule: '/clickstream-$xhr'
  why: sends
";
    let read = items(own);
    assert_eq!(
        (read[0].rule.as_deref(), read[0].media.as_deref()),
        (Some("||video.example/s/player/*/base.js$script"), None)
    );
    assert_eq!(read[0].leaves.as_deref(), Some("#player.skeleton"));
    assert_eq!(
        (read[1].rule.as_deref(), read[1].media.as_deref()),
        (None, Some("||cdn.video.example/videoplayback$xhr,media"))
    );
    assert_eq!(read[1].leaves.as_deref(), Some("#movie_player"));
    assert_eq!(read[2].leaves, None);

    let i = interception(own, &[], "[]");
    let page = url("https://video.example/watch?v=1");
    // A media item names a request of the types it names, whatever they are: a data request too.
    let segment = url("https://r1.cdn.video.example/videoplayback?itag=1");
    for to in [Destination::Data, Destination::Media] {
        assert_eq!(i.of(&segment, Some(&page), to), Listing::Media, "{to:?}");
        assert_eq!(i.leaves(&segment, Some(&page), to), ["#movie_player"]);
    }
    assert_eq!(
        i.of(&segment, Some(&page), Destination::Script),
        Listing::Clear
    );
    assert!(
        i.leaves(&segment, Some(&page), Destination::Script)
            .is_empty()
    );
    // A rule says what it leaves too; one that says nothing leaves nothing.
    let player = url("https://video.example/s/player/a1b2/base.js");
    assert_eq!(i.of(&player, Some(&page), Destination::Script), OWN_RULE);
    assert_eq!(
        i.leaves(&player, Some(&page), Destination::Script),
        ["#player.skeleton"]
    );
    let sends = url("https://video.example/clickstream-send");
    assert_eq!(i.of(&sends, Some(&page), Destination::Data), OWN_RULE);
    assert!(i.leaves(&sends, Some(&page), Destination::Data).is_empty());
    // Which rules may name each kind.
    let may = |rule, media| MayName { rule, media };
    assert_eq!(i.may_name(Destination::Data), may(true, true));
    assert_eq!(i.may_name(Destination::Media), may(false, true));
    assert_eq!(i.may_name(Destination::Script), may(true, false));
    assert_eq!(i.may_name(Destination::Font), may(false, false));
    // An anti-bot vendor's request is told first.
    let vendor = interception(own, &[], "- id: v\n  hosts: ['cdn.video.example']\n");
    assert_eq!(
        vendor.of(&segment, Some(&page), Destination::Data),
        Listing::AntiBot
    );
}

#[test]
fn a_media_or_leaves_that_does_not_compile_refuses_the_set_naming_the_item() {
    let bad = |yaml: &str| compile(yaml).unwrap_err();
    // An item has a rule or a media, one of them.
    for yaml in [
        "- id: n\n  why: w\n",
        "- id: n\n  rule: '||x.example^$script'\n  media: '||x.example^$xhr'\n  why: w\n",
    ] {
        let e = bad(yaml);
        assert!(
            e.contains("block item \"n\"") && e.contains("a `rule` or a `media`"),
            "{e}"
        );
    }
    // A media rule is checked as a rule is.
    for (media, says) in [
        ("||x.example^", "names no type"),
        ("@@||x.example^$xhr", "exception"),
        ("||x.example^$xhr,domain=a.example", "names the sites"),
        ("a b", "without spaces"),
    ] {
        let e = bad(&format!("- id: m\n  media: '{media}'\n  why: w\n"));
        assert!(
            e.contains("block item \"m\"") && e.contains("media") && e.contains(says),
            "{media}: {e}"
        );
    }
    // What an item leaves is a CSS selector, of a rule or a media.
    for item in ["media: '||x.example^$xhr'", "rule: '||x.example^$script'"] {
        let e = bad(&format!(
            "- id: l\n  {item}\n  why: w\n  leaves: '#player['\n"
        ));
        assert!(
            e.contains("block item \"l\"") && e.contains("leaves \"#player[\""),
            "{e}"
        );
    }
    compile("- id: m\n  media: '||x.example^$xhr'\n  why: w\n  leaves: '#player'\n").unwrap();
}

/// The base seed's two video items.
#[test]
fn the_base_seeds_youtube_items_name_the_player_and_its_segments() {
    let i = crate::judge::judges::base().interception();
    let page = url("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
    let player = url("https://www.youtube.com/s/player/1f8742dc/player_ias.vflset/en_US/base.js");
    assert_eq!(
        i.of(&player, Some(&page), Destination::Script),
        Listing::Named {
            own_rule: true,
            other_site: false
        }
    );
    assert_eq!(
        i.leaves(&player, Some(&page), Destination::Script),
        ["#player.skeleton"]
    );
    let segment = url("https://rr3---sn-a5mekn6s.googlevideo.com/videoplayback?expire=1&itag=243");
    for to in [Destination::Data, Destination::Media] {
        assert_eq!(i.of(&segment, Some(&page), to), Listing::Media, "{to:?}");
        assert_eq!(i.leaves(&segment, Some(&page), to), ["#movie_player"]);
    }
    assert!(i.may_name(Destination::Data).media);
}

#[test]
fn the_base_seeds_items_compile() {
    crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
}

/// A bench-origin fixture set, listed after the base one.
#[test]
fn the_bench_origins_set_names_its_listed_script() {
    let bench = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/judge/bench-origin");
    let set = crate::judge::judges::compiled(&[crate::judge::judges::base_dir(), bench]);
    let i = crate::judge::Judge::new(
        set,
        crate::judge::Limits::default(),
        Arc::new(nr_testing::site::PassThrough),
        nr_shared::time::Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    )
    .interception();
    let page = url("http://nr-bench-origin/nr-shell/listed.html");
    let of = |u: &str| i.of(&url(u), Some(&page), Destination::Script);
    assert_eq!(
        of("http://nr-bench-frame/nr-shell/listed/tracker.js?from=frame"),
        Listing::Named {
            own_rule: true,
            other_site: true
        }
    );
    assert_eq!(
        of("http://nr-bench-origin/nr-shell/listed/tracker.js?from=own"),
        Listing::Clear
    );
    // `media.html`'s video segment, fetched as data, fails as media, leaving its player's
    // placeholder.
    let page = url("http://nr-bench-origin/nr-shell/media.html");
    let segment = url("http://nr-bench-origin/nr-shell/media/videoplayback?segment=1");
    assert_eq!(
        i.of(&segment, Some(&page), Destination::Data),
        Listing::Media
    );
    assert_eq!(
        i.leaves(&segment, Some(&page), Destination::Data),
        ["#player"]
    );
}

#[test]
fn each_list_is_compiled_on_its_own_and_its_exceptions_lift_its_own_rules() {
    let i = interception(
        "[]",
        &[
            "||ads.example^\n@@||ads.example/ok/\n",
            "||ads.example/ok/\n||px.example^\n",
        ],
        "[]",
    );
    let page = url(PAGE);
    let of = |u: &str| i.of(&url(u), Some(&page), Destination::Script);
    assert_eq!(of("https://ads.example/a.js"), LIST_OTHER);
    assert_eq!(of("https://px.example/a.js"), LIST_OTHER);
    assert_eq!(
        of("https://ads.example/ok/a.js"),
        LIST_OTHER,
        "the first list's exception lifts its own rule, not the second's"
    );
    let lists = BlockLists::compile(&[
        (
            "https://lists.example/a.txt".into(),
            "||a.example^\n".into(),
        ),
        (
            "https://lists.example/b.txt".into(),
            "||b.example^\n".into(),
        ),
    ]);
    assert_eq!(
        lists.compiled(),
        ["https://lists.example/a.txt", "https://lists.example/b.txt"]
    );
    assert!(lists.refused().is_empty());
}

#[test]
fn a_list_the_package_fails_on_is_refused_with_what_it_said() {
    let failed = adapt::alone(|| -> u8 { panic!("a rule it cannot read") }).unwrap_err();
    assert!(failed.contains("a rule it cannot read"), "{failed}");
    let failed = adapt::alone(|| -> u8 { std::panic::panic_any(7_u8) }).unwrap_err();
    assert!(failed.contains("saying nothing readable"), "{failed}");
    assert_eq!(adapt::alone(|| 7), Ok(7));
}
