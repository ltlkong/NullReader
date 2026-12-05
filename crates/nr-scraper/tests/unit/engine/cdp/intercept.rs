use crate::judge::RequestKind;
use bytes::Bytes;
use cdp_pilot::ResourceType;
use http::{HeaderMap, HeaderValue};

use super::*;
use crate::engine::requests::PagePolicy;

fn shown(policy: &dyn RequestPolicy) -> Vec<ResourceType> {
    patterns(policy)
        .into_iter()
        .map(|p| {
            assert_eq!(p.url, None, "typed, not every request");
            p.kind.unwrap()
        })
        .collect()
}

/// A policy that asks about its kinds and sends everything.
struct Asks(Vec<RequestKind>);

#[async_trait]
impl RequestPolicy for Asks {
    fn asks(&self) -> &[RequestKind] {
        &self.0
    }

    fn kind(&self, named: RequestKind, _: &HeaderMap) -> RequestKind {
        named
    }

    async fn decide(&self, _: Asked<'_>, _: Option<ReadBody>, _: Option<ReadCookies>) -> Decision {
        Decision::Send
    }

    fn given(&self, _: &Served) {}

    fn body_unread(&self) {}
}

#[test]
fn a_policy_asking_nothing_pauses_nothing() {
    assert!(shown(&Asks(Vec::new())).is_empty());
}

#[test]
fn the_policy_pauses_its_kinds_before_they_are_sent() {
    use ResourceType::{Fetch, Image, Media, Xhr};
    let asked = Asks(vec![
        RequestKind::Image,
        RequestKind::Media,
        RequestKind::Data,
    ]);
    assert_eq!(shown(&asked), [Image, Media, Xhr, Fetch]);
}

#[test]
fn a_request_given_from_the_store_is_fulfilled_with_the_stored_headers_bytes() {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", HeaderValue::from_static("text/javascript"));
    headers.insert("age", HeaderValue::from_static("7"));
    headers.insert("x-bytes", HeaderValue::from_bytes(b"\xff").unwrap());
    let served = Served {
        headers,
        body: Bytes::from_static(b"1"),
    };
    let mut given = fulfilment(&served);
    given.sort_unstable();
    let bytes: [(&str, &[u8]); 3] = [
        ("age", b"7"),
        ("content-type", b"text/javascript"),
        ("x-bytes", b"\xff"),
    ];
    assert_eq!(given, bytes, "a value that is no text as well");
}

/// Every kind of request.
const KINDS: [RequestKind; 13] = [
    RequestKind::Document,
    RequestKind::Script,
    RequestKind::Style,
    RequestKind::Image,
    RequestKind::Media,
    RequestKind::Font,
    RequestKind::TextTrack,
    RequestKind::Manifest,
    RequestKind::Prefetch,
    RequestKind::Data,
    RequestKind::Socket,
    RequestKind::Ping,
    RequestKind::Other,
];

/// The types a browser pauses by ([`cdp_pilot::Pattern`]).
const PAUSABLE: [ResourceType; 12] = [
    ResourceType::Document,
    ResourceType::Stylesheet,
    ResourceType::Image,
    ResourceType::Media,
    ResourceType::Font,
    ResourceType::Script,
    ResourceType::Xhr,
    ResourceType::Fetch,
    ResourceType::EventSource,
    ResourceType::Ping,
    ResourceType::CspViolationReport,
    ResourceType::Other,
];

#[test]
fn each_kind_pauses_types_the_browser_pauses_by_and_told_as_it() {
    // A prefetch is one by its headers, which the policy tells.
    let judge = crate::judge::judges::base();
    let policy = PagePolicy::browser(&judge, "https://shop.example/p", &[], Vec::new(), None);
    for kind in KINDS {
        let mut headers = HeaderMap::new();
        if kind == RequestKind::Prefetch {
            headers.insert("sec-purpose", HeaderValue::from_static("prefetch"));
        }
        for t in resource_types(kind) {
            assert!(PAUSABLE.contains(t), "{kind:?} pauses {t:?}");
            assert_eq!(policy.kind(kind_of(*t), &headers), kind, "{t:?}");
        }
    }
    // Paused, a text track is media and a manifest is `Other`: neither is paused as what it is.
    for kind in [
        RequestKind::TextTrack,
        RequestKind::Manifest,
        RequestKind::Socket,
    ] {
        assert!(resource_types(kind).is_empty(), "{kind:?}");
    }
    assert_eq!(kind_of(ResourceType::EventSource), RequestKind::Other);
    assert_eq!(kind_of(ResourceType::Prefetch), RequestKind::Other);
}

/// Whatever a page's policy asks about, it pauses only types the browser pauses by, each once.
#[test]
fn every_policy_pauses_only_what_the_browser_pauses_by() {
    use crate::engine::drive::Load;
    use nr_shared::model::{Delivers, Loads};
    let every = Asks(KINDS.to_vec());
    let judge = crate::judge::judges::base();
    for kind in [
        (Delivers::Page, Loads::Whole),
        (Delivers::Session, Loads::Least),
        (Delivers::Reply, Loads::Least),
    ] {
        for pictured in [true, false] {
            let unread = Load::of(kind.0, kind.1).left_out(pictured);
            let policy = PagePolicy::browser(&judge, "https://shop.example/p", &[], unread, None);
            for asked in [&policy as &dyn RequestPolicy, &every] {
                let shown = shown(asked);
                for t in &shown {
                    assert!(PAUSABLE.contains(t), "{kind:?} pauses {t:?}");
                    assert_eq!(shown.iter().filter(|s| *s == t).count(), 1, "{t:?} once");
                }
            }
        }
    }
}

/// A judge by the base seed, its interception's `media` items in place of the seed's own by one
/// item for each of `media` (a rule naming media).
fn with_media(media: &[&str]) -> crate::judge::Judge {
    use crate::judge::judges::{base_dir, read_dirs};
    let mut seeds = read_dirs(&[base_dir()]).unwrap().unwrap().seeds;
    let block = &mut seeds.interception.block;
    block.retain(|item| item.media.is_none());
    block.extend(
        media
            .iter()
            .enumerate()
            .map(|(n, rule)| crate::judge::seed::Intercept {
                id: format!("media-{n}"),
                rule: None,
                media: Some((*rule).to_string()),
                why: "a test".into(),
                leaves: None,
            }),
    );
    crate::judge::Judge::new(
        crate::judge::Compiled::compile(seeds).unwrap(),
        crate::judge::Limits::default(),
        std::sync::Arc::new(nr_testing::site::PassThrough),
        nr_shared::time::Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    )
}

/// A `media` item naming data requests has a browser's page pause its main frame's, though the
/// step's actions scroll.
#[test]
fn a_media_item_naming_data_requests_has_them_paused_whatever_the_actions() {
    use ResourceType::{Fetch, Media, Xhr};
    let scrolls = [nr_shared::model::Action::Scroll { screens: None }];
    let page = "https://video.example/watch";
    let paused = |judge: &crate::judge::Judge| {
        shown(&PagePolicy::browser(
            judge,
            page,
            &scrolls,
            Vec::new(),
            None,
        ))
    };
    let none = paused(&with_media(&[]));
    assert!(
        !none.contains(&Xhr) && !none.contains(&Fetch) && !none.contains(&Media),
        "{none:?}"
    );
    let media = paused(&with_media(&["||video.example/videoplayback$media"]));
    assert!(media.contains(&Media), "{media:?}");
    assert!(
        !media.contains(&Xhr) && !media.contains(&Fetch),
        "{media:?}"
    );
    let data = paused(&with_media(&["||video.example/videoplayback$xhr,media"]));
    for t in [Xhr, Fetch, Media] {
        assert!(data.contains(&t), "{t:?} in {data:?}");
    }
    // The base seed's own: YouTube's video segments, data requests too.
    let base = paused(&crate::judge::judges::base());
    assert!(base.contains(&Xhr) && base.contains(&Fetch), "{base:?}");
}
