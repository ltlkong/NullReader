use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::judge::seed::{Intercept, Vendor};
use nr_shared::seed::fetched::Compiled;

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn items(yaml: &str) -> Vec<Intercept> {
    serde_saphyr::from_str(yaml).unwrap()
}

/// A brand of fewer characters finds no sister site, as the base seed has it.
const SISTER_BRAND_CHARACTERS: usize = 4;

/// The seed's `items` (YAML) compiled, their selectors by the judge's CSS package.
fn compile(yaml: &str) -> Result<InterceptSeed, String> {
    let seed = InterceptionSeed {
        block: items(yaml),
        sister_brand_characters: Some(SISTER_BRAND_CHARACTERS),
        shared_hosting: Vec::new(),
    };
    InterceptSeed::compile(&seed, crate::judge::tree::packages().css.as_ref())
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
        &Compiled::<BlockLists>::of(&texts).lists,
        Arc::new(Vendors::compile(&vendors).unwrap()),
    )
}

/// What `i` says of the request to `u` of `kind` (of the main frame: `main_frame`), asked for by
/// the document at `from`.
fn listed(
    i: &Interception,
    u: &Url,
    from: Option<&Url>,
    kind: RequestKind,
    main_frame: bool,
) -> Listing {
    crate::judge::judges::wait(i.of(u, from, kind, main_frame))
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
    let of = |u: &str, to: (RequestKind, bool)| listed(&i, &url(u), Some(&page), to.0, to.1);
    assert_eq!(
        of(
            "https://cdn.tracker.example/t.js",
            (RequestKind::Script, false)
        ),
        LIST_OTHER
    );
    assert_eq!(
        of("https://tracker.example/s.css", (RequestKind::Style, false)),
        LIST_OTHER
    );
    assert_eq!(
        of(
            "https://ads.tracker.example/f.html",
            (RequestKind::Document, false)
        ),
        LIST_OTHER
    );
    // The page's own site: named, as its own site's.
    assert_eq!(
        of(
            "https://shop.example.com/ads/a.js",
            (RequestKind::Script, false)
        ),
        LIST_OWN_SITE
    );
    assert_eq!(
        of(
            "https://static.example.com/app.js",
            (RequestKind::Script, false)
        ),
        Listing::Clear
    );
}

#[test]
fn a_rule_of_the_seeds_own_names_on_any_site() {
    let own = "- id: survey\n  rule: '/survey/embed.$script'\n  why: a survey\n";
    let i = interception(own, &[], "[]");
    let page = url(PAGE);
    assert_eq!(
        listed(
            &i,
            &url("https://shop.example.com/survey/embed.prod.js"),
            Some(&page),
            RequestKind::Script,
            false
        ),
        OWN_RULE
    );
    // Only the types it names.
    assert_eq!(
        listed(
            &i,
            &url("https://shop.example.com/survey/embed.css"),
            Some(&page),
            RequestKind::Style,
            false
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
    let of = |i: &Interception, u: &str, to: (RequestKind, bool)| {
        listed(i, &url(u), Some(&page), to.0, to.1)
    };
    assert_eq!(
        of(
            &i,
            "https://shop.example.com/clickstream-send",
            (RequestKind::Data, false)
        ),
        OWN_RULE
    );
    assert_eq!(
        of(
            &i,
            "https://shop.example.com/clickstream-send",
            (RequestKind::Ping, false)
        ),
        OWN_RULE
    );
    assert_eq!(
        of(&i, "https://ads.example/x.js", (RequestKind::Script, false)),
        Listing::AntiBot
    );
    for to in [
        (RequestKind::Document, true),
        (RequestKind::Data, false),
        (RequestKind::Image, false),
    ] {
        assert_eq!(
            of(&other, "https://ads.example/x", to),
            LIST_OTHER,
            "{to:?}"
        );
    }
    assert_eq!(
        of(&other, "https://px.example/x", (RequestKind::Ping, false)),
        LIST_OTHER
    );
}

/// A reader of a script's reply: `text`, or none come yet; and how many times it was read.
fn script_reply(text: Option<&'static str>) -> (ReadBody, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = reads.clone();
    let read: ReadBody = Box::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            text.map(|text| bytes::Bytes::from_static(text.as_bytes()))
                .ok_or_else(|| "no reply yet".to_string())
        })
    });
    (read, reads)
}

/// A made-up vendor, told by its script's mark alone.
const MARKED: &str = "- id: v\n  scripts: ['\\bsensorMark\\b']\n";

#[tokio::test]
async fn a_request_back_to_the_place_a_vendors_script_came_from_is_the_vendors() {
    let i = interception("[]", &[], MARKED);
    let page = url(PAGE);
    let place = url("https://shop.example.com/v8PzNv/Ctl1/aQ9Ghy?v=2");
    let posted = url("https://shop.example.com/v8PzNv/Ctl1/aQ9Ghy");
    let (read, reads) = script_reply(Some("var sensorMark = 1;"));
    let given = i.loads_script("1", &place, read);
    // On its way, the script has sent nothing: a request to its place is the site's, its text
    // unread.
    assert_eq!(
        i.of(&posted, Some(&page), RequestKind::Data, true).await,
        Listing::Clear
    );
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    // Its load ended: its text is read, once, and the body given for the store.
    let ended = i.script_ended("1", false).expect("a script told by its text");
    assert_eq!(&ended.await.unwrap()[..], b"var sensorMark = 1;");
    // Its reply is read through what is given back too, as the store reads it.
    assert_eq!(&given().await.unwrap()[..], b"var sensorMark = 1;");
    reads.store(0, Ordering::SeqCst);
    for kind in [RequestKind::Data, RequestKind::Ping, RequestKind::Other] {
        assert_eq!(
            i.of(&posted, Some(&page), kind, true).await,
            Listing::AntiBot,
            "{kind:?}"
        );
    }
    assert_eq!(reads.load(Ordering::SeqCst), 0, "read once, as its load ended");
    // Another place of the site's, and a script loaded again from its place, are as ever.
    let another = url("https://shop.example.com/v8PzNv/Ctl1/other");
    assert_eq!(
        i.of(&another, Some(&page), RequestKind::Data, true).await,
        Listing::Clear
    );
    assert_eq!(
        i.of(&place, Some(&page), RequestKind::Script, false).await,
        Listing::Clear
    );
    // Loaded again (the next document's), its place stays the vendor's, and nothing is read.
    let (again, read_again) = script_reply(Some("var sensorMark = 1;"));
    drop(i.loads_script("2", &place, again));
    assert_eq!(
        i.of(&posted, Some(&page), RequestKind::Data, true).await,
        Listing::AntiBot
    );
    assert!(i.script_ended("2", false).is_none());
    assert_eq!(read_again.load(Ordering::SeqCst), 0);
    // A clone is of the same page; another page knows none of its scripts.
    assert_eq!(
        i.clone()
            .of(&posted, Some(&page), RequestKind::Data, true)
            .await,
        Listing::AntiBot
    );
    let other_page = interception("[]", &[], MARKED);
    assert_eq!(
        other_page
            .of(&posted, Some(&page), RequestKind::Data, true)
            .await,
        Listing::Clear
    );
}

#[tokio::test]
async fn a_request_back_to_the_place_of_a_script_not_a_vendors_is_the_sites() {
    let i = interception("[]", &[], MARKED);
    let page = url(PAGE);
    let place = url("https://shop.example.com/api/app.js");
    let (read, reads) = script_reply(Some("fetch('/api/app.js', {method: 'POST'})"));
    drop(i.loads_script("1", &place, read));
    assert!(i.script_ended("1", false).unwrap().await.is_some());
    for _ in 0..2 {
        assert_eq!(
            i.of(&place, Some(&page), RequestKind::Data, true).await,
            Listing::Clear
        );
    }
    assert_eq!(reads.load(Ordering::SeqCst), 1, "read once");
}

/// A script whose text the tool no longer held as its load ended is not read again: a request to
/// its place is not known a vendor's by it, and why is reported.
#[tokio::test]
async fn a_script_whose_text_was_not_read_as_its_load_ended_is_not_read_again() {
    let i = interception("[]", &[], MARKED);
    let page = url(PAGE);
    let place = url("https://shop.example.com/v8PzNv/Ctl1/aQ9Ghy");
    let (read, reads) = script_reply(None);
    drop(i.loads_script("1", &place, read));
    assert_eq!(i.script_ended("1", false).unwrap().await, None);
    for _ in 0..2 {
        assert_eq!(
            i.of(&place, Some(&page), RequestKind::Data, true).await,
            Listing::Clear
        );
    }
    assert_eq!(reads.load(Ordering::SeqCst), 1, "read once, as its load ended");
    // A later load of the place is told by its own text.
    let (read, _) = script_reply(Some("sensorMark()"));
    drop(i.loads_script("2", &place, read));
    assert!(i.script_ended("2", false).unwrap().await.is_some());
    assert_eq!(
        i.of(&place, Some(&page), RequestKind::Data, true).await,
        Listing::AntiBot
    );
}

/// What a page learned of its scripts is kept for its whole life: on its next step (a parked page
/// taken again), the place of a vendor's script is the vendor's before anything loads there, as a
/// script the browser gives from its memory cache is neither paused nor read.
#[tokio::test]
async fn a_pages_vendor_places_are_kept_over_its_steps() {
    let scripts = Arc::new(crate::judge::PageScripts::default());
    let page = url(PAGE);
    let place = url("https://shop.example.com/v8PzNv/Ctl1/aQ9Ghy");
    let first = interception("[]", &[], MARKED).of_page(scripts.clone());
    let (read, _) = script_reply(Some("sensorMark()"));
    drop(first.loads_script("1", &place, read));
    assert!(first.script_ended("1", false).unwrap().await.is_some());
    let next = interception("[]", &[], MARKED).of_page(scripts);
    assert_eq!(
        next.of(&place, Some(&page), RequestKind::Data, true).await,
        Listing::AntiBot
    );
    // A page of its own knows none of them.
    assert_eq!(
        interception("[]", &[], MARKED)
            .of(&place, Some(&page), RequestKind::Data, true)
            .await,
        Listing::Clear
    );
}

/// A script whose load failed ran nothing: none of a vendor's, its text never read.
#[tokio::test]
async fn a_script_whose_load_failed_is_none_of_a_vendors_and_unread() {
    let i = interception("[]", &[], MARKED);
    let page = url(PAGE);
    let place = url("https://shop.example.com/v8PzNv/Ctl1/aQ9Ghy");
    let (read, reads) = script_reply(Some("sensorMark()"));
    drop(i.loads_script("1", &place, read));
    assert!(i.script_ended("1", true).is_none());
    assert_eq!(
        i.of(&place, Some(&page), RequestKind::Data, true).await,
        Listing::Clear
    );
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn a_lists_exception_is_honoured_and_without_lists_nothing_is_named_by_one() {
    let i = interception("[]", &["||ads.example^\n@@||ads.example/ok/\n"], "[]");
    let page = url(PAGE);
    assert_eq!(
        listed(
            &i,
            &url("https://ads.example/ok/a.js"),
            Some(&page),
            RequestKind::Script,
            false
        ),
        Listing::Clear
    );
    let none = interception("[]", &[], "[]");
    assert!(!none.may_name(RequestKind::Script, false).rule);
    assert_eq!(
        listed(
            &none,
            &url("https://ads.example/a.js"),
            Some(&page),
            RequestKind::Script,
            false
        ),
        Listing::Clear
    );
    assert!(i.may_name(RequestKind::Script, false).rule);
}

#[test]
fn a_kind_no_rule_names_is_never_named() {
    // A rule of the seed's own names its types.
    let own = interception(
        "- id: a\n  rule: '||x.example^$script,stylesheet'\n  why: a test\n",
        &[],
        "[]",
    );
    let may = |to: (RequestKind, bool)| own.may_name(to.0, to.1).rule;
    assert!(may((RequestKind::Script, false)) && may((RequestKind::Style, false)));
    assert!(!may((RequestKind::Font, false)) && !may((RequestKind::Document, false)));
    // An exception blocks nothing; a list's rule naming no type names every one.
    let typed = interception("[]", &["@@||y.example^\n||x.example^$ping\n"], "[]");
    assert!(
        typed.may_name(RequestKind::Ping, false).rule
            && !typed.may_name(RequestKind::Script, false).rule
    );
    let any = interception("[]", &["||x.example^\n"], "[]");
    for to in [
        (RequestKind::Document, false),
        (RequestKind::Script, false),
        (RequestKind::Style, false),
        (RequestKind::Font, false),
        (RequestKind::Media, false),
        (RequestKind::Ping, false),
        (RequestKind::Other, false),
    ] {
        assert_eq!(
            any.may_name(to.0, to.1),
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
    let lists = Compiled::<BlockLists>::of(&[(
        "https://lists.example/0.txt".to_string(),
        "/beacon.js$script,to=tracker.example|tracker.co.uk\n".to_string(),
    )]);
    assert!(lists.refused.is_empty(), "{:?}", lists.refused);
    let i = interception(
        "[]",
        &["/beacon.js$script,to=tracker.example|tracker.co.uk\n"],
        "[]",
    );
    let page = url(PAGE);
    let to = |u: &str| listed(&i, &url(u), Some(&page), RequestKind::Script, false);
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
    for to in [(RequestKind::Data, false), (RequestKind::Media, false)] {
        assert_eq!(
            listed(&i, &segment, Some(&page), to.0, to.1),
            Listing::Media,
            "{to:?}"
        );
        assert_eq!(
            i.leaves(&segment, Some(&page), to.0, to.1),
            ["#movie_player"]
        );
    }
    assert_eq!(
        listed(&i, &segment, Some(&page), RequestKind::Script, false),
        Listing::Clear
    );
    assert!(
        i.leaves(&segment, Some(&page), RequestKind::Script, false)
            .is_empty()
    );
    // A rule says what it leaves too; one that says nothing leaves nothing.
    let player = url("https://video.example/s/player/a1b2/base.js");
    assert_eq!(
        listed(&i, &player, Some(&page), RequestKind::Script, false),
        OWN_RULE
    );
    assert_eq!(
        i.leaves(&player, Some(&page), RequestKind::Script, false),
        ["#player.skeleton"]
    );
    let sends = url("https://video.example/clickstream-send");
    assert_eq!(
        listed(&i, &sends, Some(&page), RequestKind::Data, false),
        OWN_RULE
    );
    assert!(
        i.leaves(&sends, Some(&page), RequestKind::Data, false)
            .is_empty()
    );
    // Which rules may name each kind.
    let may = |rule, media| MayName { rule, media };
    assert_eq!(i.may_name(RequestKind::Data, false), may(true, true));
    assert_eq!(i.may_name(RequestKind::Media, false), may(false, true));
    assert_eq!(i.may_name(RequestKind::Script, false), may(true, false));
    assert_eq!(i.may_name(RequestKind::Font, false), may(false, false));
    // An anti-bot vendor's request is told first.
    let vendor = interception(own, &[], "- id: v\n  hosts: ['cdn.video.example']\n");
    assert_eq!(
        listed(&vendor, &segment, Some(&page), RequestKind::Data, false),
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
        listed(&i, &player, Some(&page), RequestKind::Script, false),
        Listing::Named {
            own_rule: true,
            other_site: false
        }
    );
    assert_eq!(
        i.leaves(&player, Some(&page), RequestKind::Script, false),
        ["#player.skeleton"]
    );
    let segment = url("https://rr3---sn-a5mekn6s.googlevideo.com/videoplayback?expire=1&itag=243");
    for to in [(RequestKind::Data, false), (RequestKind::Media, false)] {
        assert_eq!(
            listed(&i, &segment, Some(&page), to.0, to.1),
            Listing::Media,
            "{to:?}"
        );
        assert_eq!(
            i.leaves(&segment, Some(&page), to.0, to.1),
            ["#movie_player"]
        );
    }
    assert!(i.may_name(RequestKind::Data, false).media);
}

/// The base seed's players' video: an HLS stream's manifest on any host, ebay's live stream's and
/// bloomberg's as measured (2026-12-08: bloomberg's player asks its manifests of its own site, then
/// of Akamai and Fastly, each segment's address read from one). Its segments, another address of
/// the same words and the page's own document are not named: a segment is told by its reply's type
/// (activity.yaml's `media`), and none is asked once its manifest failed.
#[test]
fn the_base_seeds_hls_manifests_item_names_every_hls_manifest() {
    let i = crate::judge::judges::base().interception();
    let of = |to: &str, from: &str, kind| listed(&i, &url(to), Some(&url(from)), kind, false);
    let ebay = "https://www.ebay.com/";
    let bloomberg = "https://www.bloomberg.com/";
    let akamai = "https://bbgvod-azure-us-east1-zenko.akamaized.net/vod/vod/m/MTA0Mjk3Njk/\
                  Q2xvdWRfMTUzNzQ3MA/BetancourtV2/2";
    let fastly = "https://bbgvod-azure-us-east1-zenko.global.ssl.fastly.net/vod/vod/m/\
                  MTA0MzAzMTY/Q2xvdWRfMTUzNzc0MQ/84eb435d-ce8d-4e0a-b80c-b11700b6b14b/1";
    let live = "https://live.us.shoplive.cloud/live-p/45-5oykphHGoRNruVtxc-ue2_480p";
    for (video, page) in [
        (format!("{live}/video.m3u8?p=1"), ebay),
        (format!("{live}/audio.m3u8"), ebay),
        ("https://www.ebay.com/hls/master.m3u8".to_string(), ebay),
        (
            "https://www.bloomberg.com/media-manifest/videos/ANDROID/WIFI/\
             bbfe3bd3-0a99-422c-b183-9e27e3bc4a12.m3u8?idType=BMMP"
                .to_string(),
            bloomberg,
        ),
        (format!("{akamai}/index.m3u8"), bloomberg),
        (format!("{fastly}/index.m3u8"), bloomberg),
    ] {
        for kind in [RequestKind::Data, RequestKind::Media] {
            assert_eq!(of(&video, page, kind), Listing::Media, "{video} {kind:?}");
            assert!(
                i.leaves(&url(&video), Some(&url(page)), kind, false)
                    .is_empty(),
                "{video}"
            );
        }
    }
    for other in [
        "https://www.ebay.com/api/m3u8s/list".to_string(),
        "https://www.ebay.com/playlist.m3u8.json".to_string(),
        format!("{live}/a_16236_1956.ts"),
        format!("{akamai}/segment0.ts"),
        format!("{fastly}/segment0.ts"),
        "https://news-site.akamaized.net/vod/clip.mp4".to_string(),
    ] {
        assert_eq!(
            of(&other, bloomberg, RequestKind::Data),
            Listing::Clear,
            "{other}"
        );
    }
    let manifest = url("https://cdn.example.com/stream/index.m3u8");
    assert_eq!(
        listed(&i, &manifest, None, RequestKind::Document, true),
        Listing::Clear,
        "the page's own document"
    );
}

/// The base seed's ad-recovery sessions, named by their path on any host the service renames,
/// and a site's own analytics; addresses of the same words but another shape are not.
#[test]
fn the_base_seed_names_ad_recovery_sessions_by_their_shape_and_own_analytics() {
    let i = crate::judge::judges::base().interception();
    let of =
        |to: &str, from: &str| listed(&i, &url(to), Some(&url(from)), RequestKind::Data, false);
    let apnews = "https://apnews.com/";
    for session in [
        "https://0.cod.fairpatch.com/session/m56/9b4/kcs/g1x/apnews.com/tyo/qwhvi331tyxywywwyrqsy7yrxvfg1v3",
        "https://cod.fairpatch.com/session/jhz/oah/xzi/ezm/t04/apnews.com/ijk/qwhvi331tyxywywzv57qi1vy7y",
        "https://4.fuel.glowingstream.com/session/zha/153/apnews.com/tyo/qwhvi331tyxywyws13fjftnyr7n3",
    ] {
        assert!(
            matches!(of(session, apnews), Listing::Named { .. }),
            "{session}"
        );
    }
    // Some of its sessions come as scripts.
    let script = "https://1.cod.fairpatch.com/session/m56/1sh/xzi/apnews.com/ijk/qwhvi331tyxywywqy77yrs7ntfc";
    assert!(matches!(
        listed(
            &i,
            &url(script),
            Some(&url(apnews)),
            RequestKind::Script,
            false
        ),
        Listing::Named { .. }
    ));
    for other in [
        "https://apnews.com/session/new",
        "https://auth.example.com/session/123/456/refresh",
        "https://api.example.com/session/abc/def/example.com/user/42",
    ] {
        assert_eq!(of(other, apnews), Listing::Clear, "{other}");
    }
    for (analytics, page) in [
        ("https://vimeo.com/wh/log", "https://vimeo.com/"),
        (
            "https://www.theverge.com/SendEventData",
            "https://www.theverge.com/",
        ),
        (
            "https://e.linear.app/e/?ip=0&_=1796671091034&ver=1.257.1&compression=gzip-js",
            "https://linear.app/",
        ),
    ] {
        assert!(
            matches!(of(analytics, page), Listing::Named { .. }),
            "{analytics}"
        );
    }
    assert_eq!(
        of("https://vimeo.com/api/v2/videos", "https://vimeo.com/"),
        Listing::Clear
    );
}

#[test]
fn a_sister_site_by_brand_is_the_documents_own_and_any_other_is_another() {
    let i = interception("[]", &[], "[]");
    let another = |to: &str, from: &str| i.is_another_site(&url(to), Some(&url(from)));
    // Sister sites by brand: the brand is the first label of the document's registrable domain.
    for (to, from) in [
        (
            "https://m.media-amazon.com/i/a.jpg",
            "https://www.amazon.com/dp/1",
        ),
        (
            "https://images-na.ssl-images-amazon.com/s.css",
            "https://www.amazon.com/",
        ),
        (
            "https://images-amazon.com/x.js",
            "https://www.amazon.co.uk/",
        ),
        ("https://www.amazon.com/x.js", "https://www.amazon.co.uk/"),
        (
            "https://i.etsystatic.com/a.jpg",
            "https://www.etsy.com/listing/1",
        ),
        (
            "https://ir.ebaystatic.com/s.css",
            "https://www.ebay.com/itm/1",
        ),
        (
            "https://i5.walmartimages.com/a.jpg",
            "https://www.walmart.com/ip/1",
        ),
        // The same site, whatever its host.
        (
            "https://static.shop.example.com/a.js",
            "https://shop.example.com/p",
        ),
        ("https://www.bn.com/a.js", "https://bn.com/"),
    ] {
        assert!(!another(to, from), "{to} from {from}");
    }
    // Another site: unrelated, or the document's brand too short to find a sister (bn, go).
    for (to, from) in [
        (
            "https://www.googletagmanager.com/gtm.js",
            "https://www.amazon.com/",
        ),
        (
            "https://cdn.tracker.test/t.js",
            "https://shop.example.com/p",
        ),
        ("https://bnstatic.com/a.js", "https://www.bn.com/"),
        ("https://gocdn.com/a.js", "https://go.com/"),
        // The brand is the document's, never the request's.
        ("https://www.amazon.com/", "https://m.media-amazon.com/"),
    ] {
        assert!(another(to, from), "{to} from {from}");
    }
    // A wrong match only lets a request through: another site whose name holds the brand.
    assert!(!another(
        "https://aax.amazon-adsystem.com/x",
        "https://www.amazon.com/"
    ));
    // A host of one label is its own brand; an address has none.
    assert!(!another(
        "http://nr-bench-origin-static/a.js",
        "http://nr-bench-origin/p"
    ));
    assert!(another(
        "http://nr-bench-frame/a.js",
        "http://nr-bench-origin/p"
    ));
    assert!(another("http://10.0.0.10/a.js", "http://10.0.0.1/p"));
    assert!(!another("http://10.0.0.1:8080/a.js", "http://10.0.0.1/p"));
    assert!(another("http://[::10]/a.js", "http://[::1]/p"));
    // A brand is looked for in a site's name, never its public suffix.
    assert!(another(
        "https://www.store.shop/a.js",
        "https://www.shop.com/"
    ));
    assert!(another(
        "https://www.example.amazon/a.js",
        "https://www.amazon.com/"
    ));
    // No document known: another site; no host: no site at all.
    assert!(i.is_another_site(&url("https://shop.example.com/a.js"), None));
    assert!(!i.is_another_site(
        &url("data:text/plain,a"),
        Some(&url("https://shop.example.com/"))
    ));
}

#[test]
fn a_brand_finds_its_sisters_only_from_the_seeds_least_characters() {
    let seed = |least: usize| {
        let seed = InterceptionSeed {
            block: Vec::new(),
            sister_brand_characters: Some(least),
            shared_hosting: Vec::new(),
        };
        let compiled =
            InterceptSeed::compile(&seed, crate::judge::tree::packages().css.as_ref()).unwrap();
        Interception::new(
            &compiled,
            &BlockLists::none(),
            Arc::new(Vendors::compile(&[]).unwrap()),
        )
    };
    let (to, from) = (
        url("https://etsystatic.com/a.js"),
        url("https://www.etsy.com/"),
    );
    assert!(!seed(4).is_another_site(&to, Some(&from)));
    assert!(seed(5).is_another_site(&to, Some(&from)));
    // A brand of two characters, as short as a brand is in the base seed's examples.
    let (to, from) = (url("https://bnstatic.com/a.js"), url("https://www.bn.com/"));
    assert!(!seed(2).is_another_site(&to, Some(&from)));
    // None, or 0: refused.
    let refused = |least: Option<usize>| {
        let seed = InterceptionSeed {
            block: Vec::new(),
            sister_brand_characters: least,
            shared_hosting: Vec::new(),
        };
        InterceptSeed::compile(&seed, crate::judge::tree::packages().css.as_ref()).unwrap_err()
    };
    assert_eq!(
        refused(None),
        "interception.yaml: no sister_brand_characters"
    );
    assert_eq!(
        refused(Some(0)),
        "interception.yaml: sister_brand_characters is at least 1 character"
    );
}

/// The interception of a seed whose `shared_hosting` (YAML items) is given.
fn hosting(yaml: &str) -> Result<Interception, String> {
    let seed = InterceptionSeed {
        block: Vec::new(),
        sister_brand_characters: Some(SISTER_BRAND_CHARACTERS),
        shared_hosting: serde_saphyr::from_str(yaml).unwrap(),
    };
    let compiled = InterceptSeed::compile(&seed, crate::judge::tree::packages().css.as_ref())?;
    Ok(Interception::new(
        &compiled,
        &BlockLists::none(),
        Arc::new(Vendors::compile(&[]).unwrap()),
    ))
}

#[test]
fn a_host_on_a_shared_hosting_domain_is_no_other_site() {
    let i =
        hosting("[{ domain: cloudfront.net, why: w }, { domain: akamaized.net, why: w }]").unwrap();
    let page = url("https://www.shop.example/p/1");
    let another = |u: &str| i.is_another_site(&url(u), Some(&page));
    // The domain, or a host under it, whatever its depth.
    assert!(!another("https://d1234.cloudfront.net/app.js"));
    assert!(!another("https://cloudfront.net/app.js"));
    assert!(!another("https://shop-a.b.akamaized.net/app.css"));
    // Not under it, or not listed.
    assert!(another("https://evilcloudfront.net/a.js"));
    assert!(another("https://cloudfront.net.tracker.example/a.js"));
    assert!(another("https://site.azureedge.net/a.js"));
    // Whatever the document, a known one or none.
    assert!(!i.is_another_site(&url("https://d1.cloudfront.net/a.js"), None));
    // With none listed, a host there is another site's.
    let none = hosting("[]").unwrap();
    assert!(none.is_another_site(&url("https://d1234.cloudfront.net/app.js"), Some(&page)));
}

#[test]
fn a_shared_hosting_domain_is_a_host_name_in_lower_case_with_why() {
    for domain in [
        "''",
        "Cloudfront.net",
        "'*.cloudfront.net'",
        ".cloudfront.net",
        "cloudfront.net.",
        "cloudfront..net",
        "cloudfront.net/x",
        "'cloudfront.net:443'",
    ] {
        let e = hosting(&format!("[{{ domain: {domain}, why: w }}]")).unwrap_err();
        assert!(
            e.starts_with("interception.yaml: shared hosting domain ")
                && e.ends_with(": a domain is a host name in lower case"),
            "{domain}: {e}"
        );
    }
    assert_eq!(
        hosting("[{ domain: cloudfront.net, why: ' ' }]").unwrap_err(),
        "interception.yaml: shared hosting domain \"cloudfront.net\": a domain says `why` it is there"
    );
}

#[test]
fn the_base_seeds_items_compile() {
    crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
}

/// A bench-origin fixture set, listed after the base one.
#[test]
fn the_bench_origins_set_names_its_listed_script() {
    let bench =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/judge/bench-origin");
    let set = crate::judge::judges::compiled(&[crate::judge::judges::base_dir(), bench]);
    let i = crate::judge::Judge::new(
        nr_shared::seed::Held::new(set),
        crate::judge::Limits::default(),
        Arc::new(nr_testing::site::PassThrough),
        nr_shared::time::Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    )
    .interception();
    let page = url("http://nr-bench-origin/nr-shell/listed.html");
    let of = |u: &str| listed(&i, &url(u), Some(&page), RequestKind::Script, false);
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
        listed(&i, &segment, Some(&page), RequestKind::Data, false),
        Listing::Media
    );
    assert_eq!(
        i.leaves(&segment, Some(&page), RequestKind::Data, false),
        ["#player"]
    );
    // `earn.html`'s hosts: the made-up vendor's requests are a vendor's; its sister site by brand
    // and the made-up shared hosting's host are its own, nr-bench-frame another.
    let page = url("http://nr-bench-origin/nr-shell/earn.html");
    assert_eq!(
        listed(
            &i,
            &url("http://nr-bench-vendor/nr-shell/earn/mark.js"),
            Some(&page),
            RequestKind::Script,
            false
        ),
        Listing::AntiBot
    );
    let another = |u: &str| i.is_another_site(&url(u), Some(&page));
    assert!(!another(
        "http://nr-bench-origin-static/nr-shell/earn/mark.js"
    ));
    assert!(!another(
        "http://assets.nr-bench-hosting/nr-shell/earn/mark.js"
    ));
    assert!(another("http://nr-bench-frame/nr-shell/earn/mark.js"));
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
    let of = |u: &str| listed(&i, &url(u), Some(&page), RequestKind::Script, false);
    assert_eq!(of("https://ads.example/a.js"), LIST_OTHER);
    assert_eq!(of("https://px.example/a.js"), LIST_OTHER);
    assert_eq!(
        of("https://ads.example/ok/a.js"),
        LIST_OTHER,
        "the first list's exception lifts its own rule, not the second's"
    );
    let lists = Compiled::<BlockLists>::of(&[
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
        lists.compiled,
        ["https://lists.example/a.txt", "https://lists.example/b.txt"]
    );
    assert!(lists.refused.is_empty());
}

#[test]
fn a_list_the_package_fails_on_is_refused_with_what_it_said() {
    let failed = adapt::alone(|| -> u8 { panic!("a rule it cannot read") }).unwrap_err();
    assert!(failed.contains("a rule it cannot read"), "{failed}");
    let failed = adapt::alone(|| -> u8 { std::panic::panic_any(7_u8) }).unwrap_err();
    assert!(failed.contains("saying nothing readable"), "{failed}");
    assert_eq!(adapt::alone(|| 7), Ok(7));
}
