use bytes::Bytes;

use super::*;

fn at(ms: u64) -> Instant {
    Instant::now() + Duration::from_millis(ms)
}

impl Activity {
    /// A request sent with headers the test names.
    fn send(&mut self, id: String, url: &str, kind: RequestKind, _: &HeaderMap, at: Instant) {
        self.told(id, url, kind, false, at);
    }

    /// A request sent that the request policy told `named` by a rule or not.
    fn told(&mut self, id: String, url: &str, kind: RequestKind, named: bool, at: Instant) {
        let listing = if named {
            Listing::Named {
                own_rule: true,
                other_site: false,
            }
        } else {
            Listing::Clear
        };
        self.listed(id, url, kind, listing, at);
    }

    /// A request sent that the request policy told `listing`.
    fn listed(&mut self, id: String, url: &str, kind: RequestKind, listing: Listing, at: Instant) {
        let sent = Sent {
            url,
            kind,
            document: None,
            listing,
        };
        self.sent(id, sent, at);
    }
}

/// The base seed's activity of a page `runs` runs; `own_bodies`.
fn activity_of(runs: Runs, own_bodies: bool) -> Activity {
    let set = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    Activity::new(set.activity(), set.intercept.own_sites(), runs, own_bodies)
}

fn browser() -> Activity {
    let mut a = activity_of(Runs::Browser, true);
    a.document("https://shop.example.com/p");
    a
}

fn data(a: &mut Activity, id: &str, url: &str) {
    a.send(id.into(), url, RequestKind::Data, &HeaderMap::new(), at(0));
}

/// A script of the page's own site is a request of its activity as another site's is: counted while
/// on its way, the newest told by its age (readiness holds the page by that age alone).
#[tokio::test(start_paused = true)]
async fn own_and_other_sites_scripts_count_alike_while_on_their_way() {
    let mut a = browser();
    let h = HeaderMap::new();
    a.send(
        "1".into(),
        "https://shop.example.com/app.js",
        RequestKind::Script,
        &h,
        at(0),
    );
    a.send(
        "2".into(),
        "https://cdn.other.net/x.js",
        RequestKind::Script,
        &h,
        at(100),
    );
    a.send(
        "3".into(),
        "https://shop.example.com/i.png",
        RequestKind::Data,
        &h,
        at(100),
    );
    a.send(
        "4".into(),
        "https://shop.example.com/s.css",
        RequestKind::Other,
        &h,
        at(100),
    );
    let c = a.counted(at(600));
    assert_eq!((c.requests_open, c.newest_request_ms), (2, Some(500)));
    a.ended("1", Ended::answered(200), at(0));
    // Got whole: asked again, it is no activity.
    a.send(
        "5".into(),
        "https://shop.example.com/app.js",
        RequestKind::Script,
        &h,
        at(700),
    );
    assert_eq!(a.counted(at(700)).requests_open, 1);
}

#[tokio::test(start_paused = true)]
async fn prefetches_and_heartbeats_are_no_activity() {
    let mut a = browser();
    a.send(
        "p".into(),
        "https://shop.example.com/next",
        RequestKind::Prefetch,
        &HeaderMap::new(),
        at(0),
    );
    assert_eq!(a.counted(at(0)).requests_open, 0);
    let h = HeaderMap::new();
    for (i, ms) in [0, 1000, 2010].into_iter().enumerate() {
        a.send(
            format!("b{i}"),
            "https://shop.example.com/ping?t=1",
            RequestKind::Data,
            &h,
            at(ms),
        );
        if i < 2 {
            a.ended(&format!("b{i}"), Ended::answered(204), at(0));
        }
    }
    assert_eq!(a.counted(at(2010)).requests_open, 0, "the third beat");
}

#[tokio::test(start_paused = true)]
async fn a_place_that_brings_no_content_counts_no_more() {
    let mut a = browser();
    let h = HeaderMap::new();
    for i in 0..3 {
        a.send(
            format!("{i}"),
            "https://shop.example.com/telemetry",
            RequestKind::Data,
            &h,
            at(i * 100),
        );
        a.ended(&format!("{i}"), Ended::answered(200), at(0));
        a.reading(0, false);
    }
    a.send(
        "x".into(),
        "https://shop.example.com/telemetry",
        RequestKind::Data,
        &h,
        at(400),
    );
    assert_eq!(a.counted(at(400)).requests_open, 0);
    a.send(
        "y".into(),
        "https://shop.example.com/api",
        RequestKind::Data,
        &h,
        at(400),
    );
    assert_eq!(a.counted(at(400)).requests_open, 1);
    // A new document (the last one's requests cancelled): what its places bring is its own.
    a.ended("x", Ended::failed(false), at(0));
    a.ended("y", Ended::failed(false), at(0));
    a.document("https://shop.example.com/next");
    a.send(
        "z".into(),
        "https://shop.example.com/telemetry",
        RequestKind::Data,
        &h,
        at(5_000),
    );
    assert_eq!(a.counted(at(5_000)).requests_open, 1);
}

#[tokio::test(start_paused = true)]
async fn a_place_is_struck_once_none_of_its_requests_is_on_its_way() {
    let mut a = browser();
    let telemetry = "https://shop.example.com/events";
    data(&mut a, "1", telemetry);
    data(&mut a, "2", telemetry);
    a.ended("1", Ended::answered(200), at(0));
    // One still on its way: no strike, however many readings.
    for _ in 0..3 {
        a.reading(0, false);
    }
    assert_eq!(a.counted(at(0)).requests_open, 1);
    // Then a strike for both, and two more ends read with nothing new.
    assert!(a.ended("2", Ended::answered(200), at(0)));
    a.reading(0, false);
    for id in ["3", "4"] {
        data(&mut a, id, telemetry);
        assert!(a.ended(id, Ended::answered(200), at(0)));
        a.reading(0, false);
    }
    // Found to bring nothing: on its way, it counts no more, and its end is no end of the page's
    // activity.
    data(&mut a, "5", telemetry);
    data(&mut a, "6", telemetry);
    assert_eq!(a.counted(at(0)).requests_open, 0);
    assert!(!a.ended("6", Ended::answered(200), at(0)));
    // New content after one of its ends forgives it: the one on its way counts again.
    a.reading(1, false);
    assert_eq!(a.counted(at(0)).requests_open, 1);
}

/// Each of `ids` sent to `url` as `kind`, then ended, then a reading with no new content: a strike
/// of its place.
fn ends_with_nothing_new(
    a: &mut Activity,
    ids: &[&str],
    url: &dyn Fn(&str) -> String,
    kind: RequestKind,
) {
    for id in ids {
        a.send((*id).into(), &url(id), kind, &HeaderMap::new(), at(0));
        a.ended(id, Ended::answered(200), at(0));
        a.reading(0, false);
    }
}

/// Another site's host is one place: its scripts, style sheets and data requests are struck
/// together, whatever their paths, and once struck none of them holds the page, on a browser as on
/// a renderer (which holds every script).
#[tokio::test(start_paused = true)]
async fn another_sites_host_that_brings_no_content_stops_holding_the_page() {
    for runs in [Runs::Browser, Runs::Renderer] {
        let mut a = activity_of(runs, false);
        a.document("https://shop.example.com/p");
        let tag = |id: &str| format!("https://tags.other.net/{id}/t.js");
        ends_with_nothing_new(&mut a, &["1", "2"], &tag, RequestKind::Script);
        a.send(
            "3".into(),
            &tag("3"),
            RequestKind::Script,
            &HeaderMap::new(),
            at(0),
        );
        assert_eq!(a.counted(at(0)).requests_open, 1, "{runs:?}: two strikes");
        a.ended("3", Ended::answered(200), at(0));
        a.reading(0, false);
        for (id, url, kind) in [
            ("4", "https://tags.other.net/4/t.js", RequestKind::Script),
            ("5", "https://tags.other.net/view.css", RequestKind::Style),
            ("6", "https://tags.other.net/collect?v=2", RequestKind::Data),
        ] {
            a.send(id.into(), url, kind, &HeaderMap::new(), at(0));
        }
        assert_eq!(a.counted(at(0)).requests_open, 0, "{runs:?}: struck");
        assert!(a.open_addresses().is_empty(), "{runs:?}");
        // Its end is no end of the page's activity; another host is a place of its own.
        assert!(!a.ended("4", Ended::answered(200), at(10)), "{runs:?}");
        a.send(
            "7".into(),
            "https://cdn.third.net/4/t.js",
            RequestKind::Script,
            &HeaderMap::new(),
            at(0),
        );
        assert_eq!(a.counted(at(0)).requests_open, 1, "{runs:?}");
    }
}

/// A struck host whose request brings content after all is forgiven: its requests count again, and
/// it is struck again only after `no_content_strikes` more readings running with nothing new.
#[tokio::test(start_paused = true)]
async fn another_sites_host_that_brings_content_later_is_forgiven() {
    let mut a = browser();
    let widget = |id: &str| format!("https://widget.other.net/chunk-{id}.js");
    ends_with_nothing_new(&mut a, &["1", "2", "3"], &widget, RequestKind::Script);
    a.send(
        "4".into(),
        &widget("4"),
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    assert_eq!(a.counted(at(0)).requests_open, 0, "struck");
    // Its comments drawn after its end.
    a.ended("4", Ended::answered(200), at(0));
    a.reading(3, false);
    a.send(
        "5".into(),
        &widget("5"),
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    assert_eq!(a.counted(at(0)).requests_open, 1, "forgiven");
    a.ended("5", Ended::answered(200), at(0));
    a.reading(0, false);
    ends_with_nothing_new(&mut a, &["6"], &widget, RequestKind::Script);
    a.send(
        "7".into(),
        &widget("7"),
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    assert_eq!(a.counted(at(0)).requests_open, 1, "two strikes since");
}

/// A tracker that asks a new random path each time is one place, its host: its no-content strikes
/// add up, and asked at an even pace it is a heartbeat (reuters' `seal.grandband.biz`).
#[tokio::test(start_paused = true)]
async fn a_tracker_asking_a_new_random_path_each_time_is_one_place() {
    let mut a = activity_of(Runs::Browser, false);
    a.document("https://www.reuters.com/world/");
    let seal = |id: &str| {
        format!(
            "https://seal.grandband.biz/session/{id}x7Qk2/{id}Lp9Z/{id}/www.reuters.com/{id}Rt4/e"
        )
    };
    ends_with_nothing_new(&mut a, &["a1", "b2", "c3"], &seal, RequestKind::Data);
    a.send(
        "d4".into(),
        &seal("d4"),
        RequestKind::Data,
        &HeaderMap::new(),
        at(0),
    );
    assert_eq!(a.counted(at(0)).requests_open, 0, "struck as one place");

    let mut a = activity_of(Runs::Browser, false);
    a.document("https://www.reuters.com/world/");
    for (id, ms) in [("a1", 0), ("b2", 1_000), ("c3", 2_000)] {
        a.send(
            id.into(),
            &seal(id),
            RequestKind::Data,
            &HeaderMap::new(),
            at(ms),
        );
    }
    let c = a.counted(at(2_000));
    assert_eq!(c.requests_open, 2, "the third ask a beat");
}

/// On the page's own site a place is still a host and path: a path struck holds the page no more,
/// and another path of the same host, or of another host of the site, holds it as before.
#[tokio::test(start_paused = true)]
async fn the_pages_own_sites_places_are_hosts_and_paths() {
    let mut a = browser();
    let events = |_: &str| "https://static.example.com/svc/events".to_string();
    ends_with_nothing_new(&mut a, &["1", "2", "3"], &events, RequestKind::Data);
    for (id, url) in [
        ("4", "https://static.example.com/svc/events"),
        ("5", "https://static.example.com/svc/items"),
        ("6", "https://shop.example.com/svc/events"),
    ] {
        data(&mut a, id, url);
    }
    let c = a.counted(at(0));
    assert_eq!((c.requests_open, c.own_data_open), (2, 2));
    // Scripts of the site's own paths are struck each by its path alone.
    let chunk = |id: &str| format!("https://static.example.com/js/{id}.js");
    ends_with_nothing_new(&mut a, &["a", "b", "c"], &chunk, RequestKind::Script);
    a.send(
        "d".into(),
        &chunk("d"),
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    assert_eq!(a.counted(at(0)).requests_open, 3);
}

/// The page's own site is the judge's one recognition of it (`OwnSites`): a sister site by brand
/// (walmart's `i5.walmartimages.com`) and shared hosting (`d1234.cloudfront.net`) are the page's
/// own, their places hosts and paths; another site's place is its host.
#[tokio::test(start_paused = true)]
async fn a_sister_site_and_shared_hosting_are_the_pages_own_their_places_hosts_and_paths() {
    let mut a = activity_of(Runs::Browser, false);
    a.document("https://www.walmart.com/ip/123");
    let h = HeaderMap::new();
    for host in [
        "i5.walmartimages.com",
        "d1234.cloudfront.net",
        "tags.other.net",
    ] {
        let chunk = |id: &str| format!("https://{host}/js/{id}.js");
        ends_with_nothing_new(&mut a, &["1", "2", "3"], &chunk, RequestKind::Script);
        a.send(
            format!("{host} 4"),
            &chunk("4"),
            RequestKind::Script,
            &h,
            at(0),
        );
    }
    // Each own path struck by itself, so a new one counts; another site's host struck whole.
    assert_eq!(a.counted(at(0)).requests_open, 2);
    // The sister site's data is the page's own data.
    data(&mut a, "5", "https://i5.walmartimages.com/api/stock");
    assert_eq!(a.counted(at(0)).own_data_open, 1);
}

/// A renderer's script that came is on its way to its place until its element ran it: no reading
/// strikes its place meanwhile, and its run is its end, struck or forgiven by the next reading.
#[tokio::test(start_paused = true)]
async fn a_renderers_script_is_judged_at_its_run() {
    let mut a = renderer();
    let tag = |id: &str| format!("https://tags.other.net/{id}.js");
    a.script_added(&tag("1"));
    script(&mut a, "1", &tag("1"), 0);
    assert!(!a.ended("1", Ended::answered(200), at(10)));
    // Its host's data request ends meanwhile, with nothing new at each reading.
    data(&mut a, "c", "https://tags.other.net/collect");
    assert!(a.ended("c", Ended::answered(200), at(10)));
    for _ in 0..3 {
        a.reading(0, false);
    }
    assert_eq!(
        a.counted(at(10)).requests_open,
        1,
        "came, not run: no strike"
    );
    // Its run ends the host's last request on its way: one strike, and two more ends struck.
    assert!(a.script_ran(&tag("1"), at(20)));
    a.reading(0, false);
    ends_with_nothing_new(&mut a, &["2", "3"], &tag, RequestKind::Script);
    script(&mut a, "4", &tag("4"), 30);
    assert_eq!(a.counted(at(30)).requests_open, 0, "struck");
}

/// A request redirected to another place ended at the place it was sent to first: on its way there
/// no more, and struck there as any end is.
#[tokio::test(start_paused = true)]
async fn a_redirected_request_ended_at_its_first_place() {
    let mut a = browser();
    let h = HeaderMap::new();
    let tag = |id: &str| format!("https://tags.other.net/{id}.js");
    for id in ["1", "2", "3"] {
        a.send(id.into(), &tag(id), RequestKind::Script, &h, at(0));
        a.redirected(id, 302, &h);
        let next = format!("https://cdn.third.net/{id}.js");
        a.send(id.into(), &next, RequestKind::Script, &h, at(0));
        a.reading(0, false);
    }
    a.send("4".into(), &tag("4"), RequestKind::Script, &h, at(0));
    let c = a.counted(at(0));
    assert_eq!(
        c.requests_open, 3,
        "the first place struck, the next hops open"
    );
}

#[tokio::test(start_paused = true)]
async fn a_held_part_is_no_activity_and_counted_held_on_its_document() {
    let mut a = browser();
    data(
        &mut a,
        "1",
        "https://shop.example.com/api/list?after=abcdefgh",
    );
    a.held("1");
    // A relay's is told held only, never sent.
    a.held("2");
    let c = a.counted(at(0));
    assert_eq!((c.requests_open, c.parts_held), (0, 2));
    a.document("https://shop.example.com/next");
    assert_eq!(a.counted(at(0)).parts_held, 0);
}

/// A held part let go by an act is on its way from then, the page's activity again until it ends,
/// and no longer counted held; one a relay tells let go before sent counts as it is told sent.
#[tokio::test(start_paused = true)]
async fn a_held_part_let_go_is_activity_again_until_it_ends() {
    let mut a = browser();
    data(
        &mut a,
        "1",
        "https://shop.example.com/api/list?after=abcdefgh",
    );
    a.held("1");
    a.held("2");
    a.released("1", at(500));
    let c = a.counted(at(700));
    assert_eq!((c.requests_open, c.own_data_open, c.parts_held), (1, 1, 1));
    assert_eq!(
        c.newest_request_ms,
        Some(200),
        "on its way from its release"
    );
    assert!(a.ended("1", Ended::answered(200), at(800)));
    // The relay's: let go, then told sent.
    a.released("2", at(900));
    data(
        &mut a,
        "2",
        "https://shop.example.com/api/list?after=ijklmnop",
    );
    let c = a.counted(at(900));
    assert_eq!((c.requests_open, c.parts_held), (1, 0));
    // One held that its tool fails, never let go, is held no more and no end of the activity.
    a.held("3");
    assert!(!a.ended("3", Ended::failed(false), at(900)));
    assert_eq!(a.counted(at(900)).parts_held, 0);
}

#[tokio::test(start_paused = true)]
async fn refused_own_data_is_counted_until_answered() {
    let mut a = browser();
    let h = HeaderMap::new();
    a.send(
        "1".into(),
        "https://api.example.com/list",
        RequestKind::Data,
        &h,
        at(0),
    );
    a.ended("1", Ended::answered(403), at(0));
    a.send(
        "2".into(),
        "https://ads.other.net/x",
        RequestKind::Data,
        &h,
        at(0),
    );
    a.ended("2", Ended::answered(403), at(0));
    assert_eq!(a.counted(at(0)).own_data_refused, 1);
    a.send(
        "3".into(),
        "https://api.example.com/list",
        RequestKind::Data,
        &h,
        at(10),
    );
    a.ended("3", Ended::answered(200), at(0));
    assert_eq!(a.counted(at(10)).own_data_refused, 0);
}

#[tokio::test(start_paused = true)]
async fn own_requests_not_served_as_asked_are_kept_with_what_the_rules_read() {
    let mut a = browser();
    // Refused with a status: kept, its body asked of the tool.
    data(&mut a, "1", "https://api.example.com/list?p=1#top");
    let mut headers = HeaderMap::new();
    headers.insert("x-refused", "yes".parse().unwrap());
    a.ended(
        "1",
        Ended {
            headers,
            ..Ended::answered(403)
        },
        at(0),
    );
    // Redirected, as a browser tells it.
    data(&mut a, "2", "https://shop.example.com/api/cart");
    let mut headers = HeaderMap::new();
    headers.insert(
        "location",
        "https://check.other.net/challenge".parse().unwrap(),
    );
    a.redirected("2", 302, &headers);
    data(&mut a, "2", "https://check.other.net/challenge");
    a.ended("2", Ended::answered(200), at(0));
    // Reset by the site.
    data(&mut a, "3", "https://shop.example.com/api/prices");
    a.ended("3", Ended::failed(true), at(0));
    // Failed otherwise, another site's, a 500 of the site's, a 304.
    data(&mut a, "4", "https://shop.example.com/api/aborted");
    a.ended("4", Ended::failed(false), at(0));
    data(&mut a, "5", "https://ads.other.net/x");
    a.ended("5", Ended::answered(403), at(0));
    data(&mut a, "6", "https://shop.example.com/api/broken");
    a.ended("6", Ended::answered(500), at(0));
    data(&mut a, "7", "https://shop.example.com/api/cached");
    a.ended("7", Ended::answered(304), at(0));

    let own = a.own_requests();
    let read: Vec<_> = own
        .iter()
        .map(|r| (r.asked_url(), r.final_url(), r.status()))
        .collect();
    let list = "https://api.example.com/list?p=1";
    assert_eq!(
        read,
        [
            (list, list, Some(403)),
            (
                "https://shop.example.com/api/cart",
                "https://check.other.net/challenge",
                Some(302)
            ),
            (
                "https://shop.example.com/api/prices",
                "https://shop.example.com/api/prices",
                None
            ),
            (
                "https://shop.example.com/api/broken",
                "https://shop.example.com/api/broken",
                Some(500)
            ),
        ]
    );
    assert!(own[0].reply().unwrap().0.contains_key("x-refused"));
    // The count is of the same record: the 403 and the reset.
    assert_eq!(a.counted(at(0)).own_data_refused, 2);
    // Only a reply that may have a body is asked for: once.
    assert_eq!(a.bodies_wanted(), ["1", "6"]);
    a.body("1", Some(b"{\"why\":\"no\"}"));
    a.body("6", None);
    assert!(a.bodies_wanted().is_empty());
    assert_eq!(
        a.own_requests()[0].reply().unwrap().2.as_ref(),
        b"{\"why\":\"no\"}"
    );

    // Served after all, the place is taken back; a new document's requests are its own.
    data(&mut a, "8", "https://api.example.com/list?p=2");
    a.ended("8", Ended::answered(200), at(0));
    assert_eq!(a.own_requests().len(), 3);
    assert_eq!(a.counted(at(0)).own_data_refused, 1);
    a.document("https://shop.example.com/next");
    assert!(a.own_requests().is_empty());
    assert_eq!(a.counted(at(0)).own_data_refused, 0);
}

#[tokio::test(start_paused = true)]
async fn a_relays_reply_comes_with_its_body_and_where_it_came_from() {
    let mut a = browser();
    data(&mut a, "1", "https://shop.example.com/api/cart");
    a.ended(
        "1",
        Ended {
            from: Some("https://shop.example.com/blocked?from=cart".into()),
            body: Some(Bytes::from_static(b"denied")),
            ..Ended::answered(200)
        },
        at(0),
    );
    // Followed to the same place and served there: served as asked.
    data(&mut a, "2", "https://shop.example.com/api/list");
    a.ended(
        "2",
        Ended {
            from: Some("https://shop.example.com/api/list?v=2".into()),
            ..Ended::answered(200)
        },
        at(0),
    );
    let own = a.own_requests();
    assert_eq!(own.len(), 1);
    assert_eq!(
        own[0].final_url(),
        "https://shop.example.com/blocked?from=cart"
    );
    assert_eq!(own[0].reply().unwrap().2.as_ref(), b"denied");
    assert!(a.bodies_wanted().is_empty());
    // A redirect is no refusal by itself.
    assert_eq!(a.counted(at(0)).own_data_refused, 0);
}

#[tokio::test(start_paused = true)]
async fn own_requests_are_kept_up_to_their_bound_and_bodies_only_when_read() {
    let mut a = activity_of(Runs::Browser, false);
    a.document("https://shop.example.com/p");
    for i in 0..crate::judge::OWN_REQUESTS + 4 {
        let id = i.to_string();
        data(&mut a, &id, &format!("https://shop.example.com/api/{i}"));
        a.ended(
            &id,
            Ended {
                body: Some(Bytes::from_static(b"body")),
                ..Ended::answered(403)
            },
            at(0),
        );
    }
    let own = a.own_requests();
    assert_eq!(own.len(), crate::judge::OWN_REQUESTS);
    assert_eq!(own[0].asked_url(), "https://shop.example.com/api/0");
    assert_eq!(
        a.counted(at(0)).own_data_refused,
        crate::judge::OWN_REQUESTS as u64
    );
    // No rule reads a body: none is kept, none asked for.
    assert!(own.iter().all(|r| r.reply().unwrap().2.is_empty()));
    assert!(a.bodies_wanted().is_empty());
    // A place kept is still told its site's last word past the bound.
    data(&mut a, "again", "https://shop.example.com/api/0");
    a.ended("again", Ended::answered(429), at(0));
    let own = a.own_requests();
    assert_eq!(own.len(), crate::judge::OWN_REQUESTS);
    assert_eq!(own.last().unwrap().status(), Some(429));
}

/// The page's own site holds every host of its registrable domain (the public suffix list's).
#[tokio::test(start_paused = true)]
async fn the_pages_own_site_is_its_registrable_domain() {
    let mut a = activity_of(Runs::Browser, false);
    a.document("https://www.example.co.uk/p");
    data(&mut a, "1", "https://api.shop.example.co.uk/x");
    data(&mut a, "2", "https://other.co.uk/x");
    assert_eq!(a.counted(at(0)).own_data_open, 1);
}

#[tokio::test(start_paused = true)]
async fn a_renderer_holds_every_script() {
    let mut a = activity_of(Runs::Renderer, false);
    a.document("https://shop.example.com/");
    a.send(
        "1".into(),
        "https://cdn.other.net/x.js",
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    assert_eq!(a.counted(at(0)).requests_open, 1);
}

fn renderer() -> Activity {
    let mut a = activity_of(Runs::Renderer, false);
    a.document("https://shop.example.com/p");
    a
}

fn script(a: &mut Activity, id: &str, url: &str, ms: u64) {
    a.send(
        id.into(),
        url,
        RequestKind::Script,
        &HeaderMap::new(),
        at(ms),
    );
}

#[tokio::test(start_paused = true)]
async fn a_renderers_script_that_came_is_on_its_way_until_its_element_ran_it() {
    let mut a = renderer();
    a.script_added("https://shop.example.com/app.js#v1");
    script(&mut a, "1", "https://shop.example.com/app.js", 0);
    let c = a.counted(at(3_000));
    assert_eq!((c.requests_open, c.newest_request_ms), (1, Some(3_000)));
    // It came at 3 s: still on its way, as a request sent then.
    assert!(!a.ended("1", Ended::answered(200), at(3_000)));
    let c = a.counted(at(3_500));
    assert_eq!((c.requests_open, c.newest_request_ms), (1, Some(500)));
    // Its element ran it: an end of the page's activity.
    assert!(a.script_ran("https://shop.example.com/app.js", at(0)));
    assert_eq!(a.counted(at(3_500)).requests_open, 0);
    // A script no element waits for ends when it comes.
    script(&mut a, "2", "https://cdn.other.net/frame.js", 4_000);
    assert!(a.ended("2", Ended::answered(200), at(4_100)));
    assert!(!a.script_ran("https://cdn.other.net/frame.js", at(0)));
}

#[tokio::test(start_paused = true)]
async fn an_element_that_ran_before_its_script_was_told_holds_nothing() {
    let mut a = renderer();
    a.script_added("https://shop.example.com/a.js");
    script(&mut a, "1", "https://shop.example.com/a.js", 0);
    assert!(!a.script_ran("https://shop.example.com/a.js", at(0)));
    assert!(a.ended("1", Ended::answered(200), at(10)));
    assert_eq!(a.counted(at(10)).requests_open, 0);
}

#[tokio::test(start_paused = true)]
async fn a_script_whose_element_never_runs_it_counts_while_young_from_when_it_came() {
    let mut a = renderer();
    a.script_added("https://shop.example.com/never.js");
    script(&mut a, "1", "https://shop.example.com/never.js", 0);
    a.ended("1", Ended::answered(200), at(1_000));
    let c = a.counted(at(3_000));
    assert_eq!((c.requests_open, c.newest_request_ms), (1, Some(2_000)));
    // The next document's elements run nothing of the last one's.
    a.document("https://shop.example.com/q");
    assert_eq!(a.counted(at(3_000)).requests_open, 0);
}

/// An end of a request of the activity is the page's work.
#[tokio::test(start_paused = true)]
async fn an_end_of_the_activity_is_the_pages_work_and_another_requests_none() {
    let mut a = browser();
    let h = HeaderMap::new();
    for n in 0..300u64 {
        for (kind, url) in [
            (RequestKind::Image, "https://shop.example.com/pixel.gif"),
            (RequestKind::Prefetch, "https://shop.example.com/next"),
            (RequestKind::Font, "https://shop.example.com/f.woff2"),
        ] {
            let id = format!("{kind:?}{n}");
            a.send(id.clone(), url, kind, &h, at(n * 10));
            assert!(!a.ended(&id, Ended::answered(204), at(n * 10 + 5)));
        }
    }
    assert_eq!(a.counted(at(3_000)).since_ended_ms, None);
    data(&mut a, "data", "https://shop.example.com/api/items");
    assert!(a.ended("data", Ended::answered(200), at(1_000)));
    assert_eq!(a.counted(at(3_000)).since_ended_ms, Some(2_000));
    // A new document has none of its own yet.
    a.document("https://shop.example.com/q");
    assert_eq!(a.counted(at(3_000)).since_ended_ms, None);
    // A renderer's script ends as its element runs it.
    let mut a = renderer();
    a.script_added("https://shop.example.com/app.js");
    script(&mut a, "1", "https://shop.example.com/app.js", 0);
    assert!(!a.ended("1", Ended::answered(200), at(100)));
    assert_eq!(a.counted(at(500)).since_ended_ms, None);
    assert!(a.script_ran("https://shop.example.com/app.js", at(400)));
    assert_eq!(a.counted(at(500)).since_ended_ms, Some(100));
}

#[tokio::test(start_paused = true)]
async fn a_renderers_data_request_ends_as_its_reply_comes() {
    let mut a = renderer();
    data(&mut a, "1", "https://shop.example.com/api/items");
    assert!(a.ended("1", Ended::answered(200), at(10)));
    assert_eq!(a.counted(at(10)).requests_open, 0);
}

/// A page's script that adds a style sheet may draw only once it came: the sheet is the page's
/// activity until it comes, on a browser as on a renderer; one the interception names is none.
#[tokio::test(start_paused = true)]
async fn a_style_sheet_is_on_its_way_until_it_comes() {
    for runs in [Runs::Browser, Runs::Renderer] {
        let mut a = activity_of(runs, false);
        a.document("https://shop.example.com/");
        a.told(
            "1".into(),
            "https://cdn.other.net/view.css",
            RequestKind::Style,
            false,
            at(0),
        );
        a.told(
            "2".into(),
            "https://tracker.example/t.css",
            RequestKind::Style,
            true,
            at(0),
        );
        assert_eq!(a.counted(at(100)).requests_open, 1, "{runs:?}");
        assert!(a.ended("1", Ended::answered(200), at(200)), "{runs:?}");
        assert_eq!(a.counted(at(200)).requests_open, 0, "{runs:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_browsers_script_ends_when_it_comes() {
    let mut a = browser();
    a.script_added("https://shop.example.com/app.js");
    a.send(
        "1".into(),
        "https://shop.example.com/app.js",
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    assert!(a.ended("1", Ended::answered(200), at(10)));
    assert_eq!(a.counted(at(10)).requests_open, 0);
}

#[tokio::test(start_paused = true)]
async fn a_request_told_named_is_no_activity_but_a_renderers_script() {
    for (runs, open) in [(Runs::Browser, 1), (Runs::Renderer, 2)] {
        let mut a = activity_of(runs, false);
        a.document("https://shop.example.com/");
        // A renderer's script counts, named or not.
        for (id, url, kind, named) in [
            (
                "1",
                "https://shop.example.com/p/pb.js",
                RequestKind::Script,
                true,
            ),
            (
                "2",
                "https://shop.example.com/clickstream-send",
                RequestKind::Data,
                true,
            ),
            (
                "3",
                "https://shop.example.com/app.js",
                RequestKind::Script,
                false,
            ),
        ] {
            a.told(id.into(), url, kind, named, at(0));
        }
        assert_eq!(a.counted(at(0)).requests_open, open, "{runs:?}");
    }
}

/// Three evenly spaced asks of one place are a heartbeat; with an act of the request's own before
/// the third, its asks are the act's and start the beats anew.
#[tokio::test(start_paused = true)]
async fn an_act_starts_every_places_beats_anew() {
    let list = "https://shop.example.com/s/query?page=";
    for act in [false, true] {
        let mut a = browser();
        for (n, ms) in [(1, 0), (2, 1_000), (3, 2_000)] {
            if act && n == 3 {
                a.acted();
            }
            let id = n.to_string();
            a.send(
                id,
                &format!("{list}{n}"),
                RequestKind::Data,
                &HeaderMap::new(),
                at(ms),
            );
            if n < 3 {
                assert!(a.ended(&n.to_string(), Ended::answered(200), at(ms + 100)));
            }
        }
        let open = a.counted(at(2_000)).requests_open;
        assert_eq!(open, u64::from(act), "with an act: {act}");
    }
}

/// A place struck `no_content_strikes` times is no activity; an act of the request's own starts
/// its strikes anew, and its requests on their way and its next count again.
#[tokio::test(start_paused = true)]
async fn an_act_starts_every_places_strikes_anew() {
    let mut a = browser();
    let list = "https://shop.example.com/s/query";
    for id in ["1", "2", "3"] {
        data(&mut a, id, list);
        assert!(a.ended(id, Ended::answered(200), at(0)));
        a.reading(0, false);
    }
    data(&mut a, "4", list);
    assert_eq!(a.counted(at(0)).requests_open, 0, "struck");
    a.acted();
    assert_eq!(
        a.counted(at(0)).requests_open,
        1,
        "on its way, counted again"
    );
    data(&mut a, "5", list);
    let c = a.counted(at(0));
    assert_eq!((c.requests_open, c.own_data_open), (2, 2));
}

/// An anti-bot vendor's request is no activity of the page's, but tells its vendor at work while it
/// is on its way: a check's bound is extended by it.
#[tokio::test(start_paused = true)]
async fn a_vendors_request_on_its_way_is_its_vendor_at_work_and_no_activity() {
    let mut a = browser();
    a.told(
        "own".into(),
        "https://shop.example.com/api/cart",
        RequestKind::Data,
        true,
        at(0),
    );
    assert!(!a.vendor_working(), "a request a rule named is no vendor's");
    a.listed(
        "sensor".into(),
        "https://shop.example.com/v8PzNv/d/J/ssGYIHQP6B7K/5DfaXJJVDJJktQ/eXZvAQ/WBx/QXGkyFXE",
        RequestKind::Data,
        Listing::AntiBot,
        at(0),
    );
    assert!(a.vendor_working());
    assert_eq!(a.counted(at(0)).requests_open, 0, "neither is activity");
    assert!(
        !a.ended("sensor", Ended::answered(201), at(100)),
        "its end is no work of the page's"
    );
    assert!(!a.vendor_working(), "its request ended");
}

/// A reply's head of `content_type`.
fn reply_of(content_type: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, content_type.parse().unwrap());
    headers
}

/// A stream (a data request answered with a stream's type) is the page's activity, its own data on
/// its way, until its first bytes come (2026-12-08: logic fix; the owner picked recognition by the
/// request header, and is asked); from then a live channel: none of the page's activity, its end
/// nothing, on a browser as on a renderer (owner, 2026-12-08).
#[tokio::test(start_paused = true)]
async fn a_stream_is_activity_until_its_first_bytes_then_a_live_channel() {
    for runs in [Runs::Browser, Runs::Renderer] {
        let mut a = activity_of(runs, false);
        a.document("https://shop.example.com/p");
        data(&mut a, "s", "https://shop.example.com/stream");
        let counted = a.counted(at(10));
        assert_eq!(
            (counted.requests_open, counted.own_data_open),
            (1, 1),
            "{runs:?}: its head alone came"
        );
        // Its first bytes are an end of the page's activity: the page is read for what they bring.
        let stream = reply_of("text/event-stream; charset=utf-8");
        assert!(a.began("s", Some(200), &stream, at(500)), "{runs:?}");
        let counted = a.counted(at(600));
        assert_eq!(
            (counted.requests_open, counted.own_data_open),
            (0, 0),
            "{runs:?}"
        );
        assert_eq!(counted.since_ended_ms, Some(100), "{runs:?}");
        assert!(a.open_data(at(600)).is_empty(), "{runs:?}: it is answered");
        assert!(a.open_addresses().is_empty(), "{runs:?}");
        // Told again, nothing more: it began once.
        assert!(!a.began("s", Some(200), &stream, at(700)), "{runs:?}");
        // Its end, whenever it comes, ends nothing: no work, no refused own data.
        assert!(!a.ended("s", Ended::failed(true), at(9_000)), "{runs:?}");
        assert_eq!(a.counted(at(9_000)).own_data_refused, 0, "{runs:?}");
        assert_eq!(a.counted(at(9_000)).since_ended_ms, Some(8_500), "{runs:?}");
    }
}

/// A stream that sends nothing is held as any data request that never answers.
#[tokio::test(start_paused = true)]
async fn a_stream_that_sends_nothing_is_held_as_a_data_request() {
    let mut a = browser();
    data(&mut a, "s", "https://shop.example.com/stream");
    assert_eq!(a.counted(at(30_000)).own_data_open, 1);
    assert_eq!(
        a.open_addresses(),
        ["https://shop.example.com/stream"],
        "named among the requests open"
    );
}

/// What a reply is, its first bytes tell only of a data request answered `2xx` with a stream's
/// type: a reply of JSON (asked with an Accept naming event-stream or not), a stream's type with an
/// error status and a script are waited for until they end.
#[tokio::test(start_paused = true)]
async fn a_reply_that_is_no_stream_is_waited_for_until_it_ends() {
    let mut a = browser();
    data(&mut a, "json", "https://shop.example.com/api/quote");
    assert!(!a.began("json", Some(200), &reply_of("application/json"), at(100)));
    data(&mut a, "error", "https://shop.example.com/api/live");
    assert!(!a.began("error", Some(500), &reply_of("text/event-stream"), at(100)));
    a.send(
        "script".into(),
        "https://shop.example.com/app.js",
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    assert!(!a.began("script", Some(200), &reply_of("text/event-stream"), at(100)));
    data(&mut a, "untyped", "https://shop.example.com/api/more");
    assert!(!a.began("untyped", Some(200), &HeaderMap::new(), at(100)));
    let counted = a.counted(at(200));
    assert_eq!((counted.requests_open, counted.own_data_open), (4, 3));
    assert!(a.ended("json", Ended::answered(200), at(300)));
    assert_eq!(a.counted(at(300)).requests_open, 3);
}

/// A stream once begun is nothing of its place: none of its requests on their way, so the others
/// are struck when they bring nothing, and its ask no beat of a heartbeat.
#[tokio::test(start_paused = true)]
async fn a_live_stream_is_nothing_of_its_place() {
    let mut a = browser();
    let feed = |id: &str| format!("https://feed.other.net/{id}");
    data(&mut a, "s", &feed("stream"));
    // On its way, its place is not struck.
    ends_with_nothing_new(&mut a, &["1", "2", "3"], &feed, RequestKind::Data);
    data(&mut a, "4", &feed("4"));
    assert_eq!(a.counted(at(0)).requests_open, 2);
    assert!(a.began("s", Some(200), &reply_of("text/event-stream"), at(0)));
    // Begun: the place's ends are read, three readings running with nothing new.
    a.ended("4", Ended::answered(200), at(0));
    a.reading(0, false);
    ends_with_nothing_new(&mut a, &["5", "6"], &feed, RequestKind::Data);
    data(&mut a, "7", &feed("7"));
    assert_eq!(a.counted(at(0)).requests_open, 0, "struck");

    // A stream asked again at an even pace (an EventSource that reconnects) is no heartbeat: each
    // holds the page until its first bytes.
    let mut a = browser();
    let live = "https://shop.example.com/live";
    for (i, ms) in [0, 1_000, 2_000].into_iter().enumerate() {
        let id = format!("s{i}");
        a.send(
            id.clone(),
            live,
            RequestKind::Data,
            &HeaderMap::new(),
            at(ms),
        );
        assert_eq!(
            a.counted(at(ms)).requests_open,
            1,
            "the stream asked at {ms} ms"
        );
        assert!(a.began(&id, Some(200), &reply_of("text/event-stream"), at(ms + 10)));
        a.ended(&id, Ended::answered(200), at(ms + 500));
    }
}

/// A player's media on a shared hosting domain (the page's own site, each segment a place of its
/// own, never struck) is the page's activity, its own data on its way, until its reply's first
/// bytes tell it is media; none of it from then, on a browser as on a renderer, its end nothing
/// (2026-12-08: logic fix).
#[tokio::test(start_paused = true)]
async fn a_players_media_on_shared_hosting_is_activity_until_its_first_bytes_then_none() {
    for runs in [Runs::Browser, Runs::Renderer] {
        let mut a = activity_of(runs, false);
        a.document("https://www.news.example/");
        let vod = |part: &str| format!("https://vod-east1.akamaized.net/vod/m/clip-1/{part}");
        for (i, (part, content_type)) in [
            ("index.m3u8", "application/x-mpegURL"),
            ("segment0.ts", "video/MP2T"),
            ("segment1.ts", "video/MP2T"),
            ("audio0.aac", "audio/aac"),
            ("manifest.mpd", "application/dash+xml"),
            ("init.mp4", "video/mp4"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("v{i}");
            let ms = 1_000 * i as u64;
            data(&mut a, &id, &vod(part));
            let counted = a.counted(at(ms + 10));
            assert_eq!(
                (counted.requests_open, counted.own_data_open),
                (1, 1),
                "{runs:?} {part}: its head alone came"
            );
            assert!(
                a.began(&id, Some(200), &reply_of(content_type), at(ms + 50)),
                "{runs:?} {part}"
            );
            let counted = a.counted(at(ms + 60));
            assert_eq!(
                (counted.requests_open, counted.own_data_open),
                (0, 0),
                "{runs:?} {part}"
            );
            assert!(a.open_addresses().is_empty(), "{runs:?} {part}");
            // Its end, however long its bytes take, ends nothing.
            assert!(
                !a.ended(&id, Ended::answered(200), at(ms + 900)),
                "{runs:?} {part}"
            );
        }
        // A part answered 206, as a range of a file is, is media too.
        data(&mut a, "range", &vod("clip.mp4"));
        assert!(a.began("range", Some(206), &reply_of("video/mp4"), at(9_000)));
        assert_eq!(a.counted(at(9_000)).requests_open, 0, "{runs:?}");
    }
}

/// What media is, its reply's type tells, as activity.yaml's `media` names it: a segment answered
/// with a generic type, media's type with an error status and another type are data requests
/// waited for until they end.
#[tokio::test(start_paused = true)]
async fn a_reply_that_is_no_media_is_waited_for_until_it_ends() {
    let mut a = browser();
    let vod = |part: &str| format!("https://vod.akamaized.net/m/{part}");
    data(&mut a, "octets", &vod("segment0.ts"));
    assert!(!a.began(
        "octets",
        Some(200),
        &reply_of("application/octet-stream"),
        at(100)
    ));
    data(&mut a, "error", &vod("segment1.ts"));
    assert!(!a.began("error", Some(404), &reply_of("video/mp2t"), at(100)));
    data(&mut a, "subtitles", &vod("captions.vtt"));
    assert!(!a.began("subtitles", Some(200), &reply_of("text/vtt"), at(100)));
    assert_eq!(a.counted(at(200)).own_data_open, 3);
}

/// A renderer's DOM that changes with no new content (a player's progress bar) grows no more once
/// `no_content_strikes` readings running found it so: it is animation (owner, 2026-12-08).
#[tokio::test(start_paused = true)]
async fn a_dom_that_changes_with_nothing_new_stops_growing_after_its_strikes() {
    let mut a = renderer();
    assert!(a.dom_grows());
    a.reading(0, true);
    a.reading(0, true);
    assert!(a.dom_grows(), "two strikes: it still grows");
    // A reading that finds it unchanged neither strikes nor forgives it.
    a.reading(0, false);
    assert!(a.dom_grows());
    a.reading(0, true);
    assert!(!a.dom_grows(), "three readings running changed it with nothing new");
    a.reading(0, true);
    assert!(!a.dom_grows());
}

/// A change that brings new content is growth: it forgives the DOM's strikes, which count anew.
#[tokio::test(start_paused = true)]
async fn a_dom_change_with_new_content_forgives_its_strikes() {
    let mut a = renderer();
    for _ in 0..3 {
        a.reading(0, true);
    }
    assert!(!a.dom_grows());
    a.reading(2, true);
    assert!(a.dom_grows(), "new content: it grows again");
    a.reading(0, true);
    a.reading(0, true);
    assert!(a.dom_grows(), "its strikes count anew");
    a.reading(0, true);
    assert!(!a.dom_grows());
}

/// An act of the request's own, and a new document, start the DOM's strikes anew, as every place's.
#[tokio::test(start_paused = true)]
async fn an_act_or_a_new_document_starts_the_doms_strikes_anew() {
    let mut a = renderer();
    for _ in 0..3 {
        a.reading(0, true);
    }
    assert!(!a.dom_grows());
    a.acted();
    assert!(a.dom_grows(), "after an act");
    for _ in 0..3 {
        a.reading(0, true);
    }
    assert!(!a.dom_grows());
    a.document("https://shop.example.com/q");
    assert!(a.dom_grows(), "on a new document");
}
