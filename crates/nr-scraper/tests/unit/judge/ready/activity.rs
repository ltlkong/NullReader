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

    /// A request sent that the request policy told `named` or not.
    fn told(&mut self, id: String, url: &str, kind: RequestKind, named: bool, at: Instant) {
        let sent = Sent {
            url,
            kind,
            document: None,
            named,
        };
        self.sent(id, sent, at);
    }
}

fn rules() -> Arc<ActivityRules> {
    crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]).activity()
}

fn browser() -> Activity {
    let mut a = Activity::new(rules(), Runs::Browser, true);
    a.document("https://shop.example.com/p");
    a
}

fn data(a: &mut Activity, id: &str, url: &str) {
    a.send(id.into(), url, RequestKind::Data, &HeaderMap::new(), at(0));
}

#[tokio::test(start_paused = true)]
async fn own_scripts_count_until_they_come_others_while_young() {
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
    assert_eq!((c.requests_open, c.own_scripts_open), (2, 1));
    assert_eq!(c.newest_request_ms, Some(500));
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

/// A script from another host of the page's own site is the page's own program too.
#[tokio::test(start_paused = true)]
async fn a_script_of_another_host_of_the_pages_site_counts_until_it_comes() {
    let mut a = browser();
    let h = HeaderMap::new();
    a.send(
        "1".into(),
        "https://static.example.com/app.js",
        RequestKind::Script,
        &h,
        at(0),
    );
    let c = a.counted(at(10_000));
    assert_eq!((c.requests_open, c.own_scripts_open), (1, 1));
    a.ended("1", Ended::answered(200), at(10_000));
    assert_eq!(a.counted(at(10_000)).requests_open, 0);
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
        a.reading(0);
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
        a.reading(0);
    }
    assert_eq!(a.counted(at(0)).requests_open, 1);
    // Then a strike for both, and two more ends read with nothing new.
    assert!(a.ended("2", Ended::answered(200), at(0)));
    a.reading(0);
    for id in ["3", "4"] {
        data(&mut a, id, telemetry);
        assert!(a.ended(id, Ended::answered(200), at(0)));
        a.reading(0);
    }
    // Found to bring nothing: on its way, it counts no more, and its end is no end of the page's
    // activity.
    data(&mut a, "5", telemetry);
    data(&mut a, "6", telemetry);
    assert_eq!(a.counted(at(0)).requests_open, 0);
    assert!(!a.ended("6", Ended::answered(200), at(0)));
    // New content after one of its ends forgives it: the one on its way counts again.
    a.reading(1);
    assert_eq!(a.counted(at(0)).requests_open, 1);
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
    let mut a = Activity::new(rules(), Runs::Browser, false);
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

#[test]
fn a_site_is_a_registrable_domain() {
    assert_eq!(site("api.shop.example.co.uk"), "example.co.uk");
    assert_eq!(site("a.example.com"), "example.com");
    assert_eq!(site("localhost"), "localhost");
}

#[tokio::test(start_paused = true)]
async fn a_renderer_holds_every_script() {
    let mut a = Activity::new(rules(), Runs::Renderer, false);
    a.document("https://shop.example.com/");
    a.send(
        "1".into(),
        "https://cdn.other.net/x.js",
        RequestKind::Script,
        &HeaderMap::new(),
        at(0),
    );
    let c = a.counted(at(0));
    assert_eq!((c.requests_open, c.own_scripts_open), (1, 0));
}

fn renderer() -> Activity {
    let mut a = Activity::new(rules(), Runs::Renderer, false);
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
    assert_eq!(a.counted(at(3_000)).own_scripts_open, 1);
    // It came at 3 s: no longer its own host's script on its way, but a request sent then.
    assert!(!a.ended("1", Ended::answered(200), at(3_000)));
    let c = a.counted(at(3_500));
    assert_eq!(
        (c.requests_open, c.own_scripts_open, c.newest_request_ms),
        (1, 0, Some(500))
    );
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
            (RequestKind::Style, "https://shop.example.com/s.css"),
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
        let mut a = Activity::new(rules(), runs, false);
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
        let c = a.counted(at(0));
        assert_eq!((c.requests_open, c.own_scripts_open), (open, 1), "{runs:?}");
    }
}
