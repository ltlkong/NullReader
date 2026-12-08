use super::*;
use crate::judge::facts::Probed;

fn ready() -> ReadyRules {
    ReadyRules {
        quiet_ms: 2_000,
        request_given_most_ms: 6_000,
        after_work_ms: 100,
        content_characters: 100,
        most_ms: 20_000,
        check_ms: 8_000,
        check_more_ms: 8_000,
    }
}

/// What the probe read of a page at rest.
fn read_at_rest() -> Probed {
    Probed {
        unidled_work: false,
        busy_ms: 0,
        since_work_ms: Some(5_000),
        new_content: 0,
        shown_characters: 200,
        content_characters: 200,
        loaders: Loaders::BroughtBack(0),
        dom_growing: None,
    }
}

/// A page at rest: its document came and was parsed, nothing on its way, read, showing content.
fn at_rest() -> Measurements {
    Measurements {
        document_ms: Some(300),
        documents: 1,
        document_loaded: true,
        unread: Some(false),
        reading: Some(read_at_rest()),
        ..Measurements::default()
    }
}

/// `at_rest` with what the probe read changed by `change`.
fn read(change: impl FnOnce(&mut Probed)) -> Measurements {
    let mut r = read_at_rest();
    change(&mut r);
    Measurements {
        reading: Some(r),
        ..at_rest()
    }
}

#[test]
fn a_page_at_rest_is_ready_and_one_not_read_waits_for_its_probe() {
    let r = ready();
    assert_eq!(r.of(&at_rest()).loading, None);
    // Before its document came, the page is loading it.
    assert_eq!(
        r.of(&Measurements::default()),
        Readiness {
            loading: Some(Loading::DocumentLoading),
            next_change: None
        }
    );
    // Parsed and not read yet: what the probe reads holds no reason until it reads, and the page
    // waits for it.
    let unread = Measurements {
        unread: Some(true),
        reading: None,
        ..at_rest()
    };
    assert_eq!(r.of(&unread).loading, Some(Loading::Unread));
}

#[test]
fn the_first_reason_holding_is_told_with_when_time_alone_changes_it() {
    let r = ready();
    let mut m = Measurements {
        requests_open: 1,
        newest_request_ms: Some(500),
        ..at_rest()
    };
    let got = r.of(&m);
    assert_eq!(got.loading, Some(Loading::RequestsOpen));
    assert_eq!(got.next_change, Some(Duration::from_millis(1_500)));
    // A request open 2 s counts no more.
    m.newest_request_ms = Some(2_000);
    assert_eq!(r.of(&m).loading, None);
    // The document first.
    m.newest_request_ms = Some(500);
    m.document_loaded = false;
    assert_eq!(r.of(&m).loading, Some(Loading::DocumentLoading));
}

/// Its main thread idle since long, a page is busy for `after_work_ms` after a request of its
/// activity last ended, and blank pages wait for it as for the thread's work.
#[test]
fn a_page_is_busy_just_after_an_end_of_its_activity() {
    let r = ready();
    let ended = Measurements {
        since_activity_ended_ms: Some(40),
        ..at_rest()
    };
    let got = r.of(&ended);
    assert_eq!(got.loading, Some(Loading::Busy));
    assert_eq!(got.next_change, Some(Duration::from_millis(60)));
    assert!(
        r.read(Loading::Busy, &ended)
            .ends_with("since_work_ms 5000, since_activity_ended_ms 40")
    );
    let past = Measurements {
        since_activity_ended_ms: Some(100),
        ..at_rest()
    };
    assert_eq!(r.of(&past).loading, None);
    // The thread's own work counts as ever, whichever came last.
    let thread = Measurements {
        since_activity_ended_ms: Some(5_000),
        ..read(|r| r.since_work_ms = Some(40))
    };
    assert_eq!(r.of(&thread).loading, Some(Loading::Busy));
    let blank = Measurements {
        since_activity_ended_ms: Some(1_000),
        ..read(|r| r.content_characters = 20)
    };
    assert_eq!(r.of(&blank).loading, Some(Loading::Blank));
}

/// A script of the page's own site holds it as any request of its activity, no longer: one whose
/// host's tunnel hangs (ft.com's `consent-notice.ft.com/cmp.js`, 10 s) holds it only while younger
/// than the time a request is given.
#[tokio::test(start_paused = true)]
async fn an_own_sites_script_holds_the_page_only_while_young() {
    let r = ready();
    let set = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    let mut a = Activity::new(set.activity(), set.intercept.own_sites(), Runs::Browser, false);
    a.document("https://www.example.com/article");
    let sent = tokio::time::Instant::now();
    let script = Sent {
        url: "https://consent.example.com/cmp.js",
        kind: crate::judge::RequestKind::Script,
        document: None,
        listing: crate::judge::Listing::Clear,
    };
    a.sent("1".into(), script, sent);
    // `at_rest`'s document came in 300 ms: a request is given 2 s.
    let measured = |ms: u64| {
        let c = a.counted(sent + Duration::from_millis(ms));
        Measurements {
            requests_open: c.requests_open,
            newest_request_ms: c.newest_request_ms,
            ..at_rest()
        }
    };
    assert_eq!(r.of(&measured(1_000)).loading, Some(Loading::RequestsOpen));
    let old = measured(10_000);
    assert_eq!(old.requests_open, 1, "still on its way");
    assert_eq!(r.of(&old).loading, None);
}

/// bloomberg's shape (owner, 2026-12-08): a page showing loaders whose only own data on its way is
/// a stream that never ends. Until its first bytes the stream holds the page as its own data on its
/// way (by its requests, its loaders shown, or brought back in view); from its first event it holds
/// it no more, however long it stays open.
#[tokio::test(start_paused = true)]
async fn a_stream_holds_a_page_its_loaders_show_until_its_first_event() {
    let r = ready();
    let set = crate::judge::judges::compiled(&[crate::judge::judges::base_dir()]);
    let mut a = Activity::new(
        set.activity(),
        set.intercept.own_sites(),
        Runs::Browser,
        false,
    );
    a.document("https://www.example.com/");
    let sent = tokio::time::Instant::now();
    let stream = Sent {
        url: "https://www.example.com/artemis/oscillator/stream",
        kind: crate::judge::RequestKind::Data,
        document: None,
        listing: crate::judge::Listing::Clear,
    };
    a.sent("1".into(), stream, sent);
    let loading = |a: &Activity| {
        let measured = |ms: u64, loaders: Loaders| {
            let c = a.counted(sent + Duration::from_millis(ms));
            Measurements {
                requests_open: c.requests_open,
                own_data_open: c.own_data_open,
                newest_request_ms: c.newest_request_ms,
                ..read(|r| r.loaders = loaders)
            }
        };
        [
            measured(500, Loaders::BroughtBack(0)),
            measured(15_000, Loaders::Shown(6)),
            measured(15_000, Loaders::BroughtBack(1)),
        ]
        .map(|m| r.of(&m).loading)
    };
    assert_eq!(
        loading(&a),
        [
            Some(Loading::RequestsOpen),
            Some(Loading::LoadersShown),
            Some(Loading::LoadersInView),
        ]
    );
    let mut reply = http::HeaderMap::new();
    reply.insert(
        http::header::CONTENT_TYPE,
        "text/event-stream".parse().unwrap(),
    );
    assert!(a.began("1", Some(200), &reply, sent + Duration::from_millis(400)));
    assert_eq!(loading(&a), [None, None, None]);
}

#[test]
fn a_request_is_given_the_time_its_document_took_within_bounds() {
    let r = ready();
    assert_eq!(r.request_given_ms(300), 2_000);
    assert_eq!(r.request_given_ms(5_100), 5_100);
    assert_eq!(r.request_given_ms(11_000), 6_000);
    // A slow document's page holds its request longer, and is said to change when the request has
    // been on its way that long.
    let slow = Measurements {
        document_ms: Some(5_100),
        requests_open: 1,
        newest_request_ms: Some(3_000),
        ..at_rest()
    };
    let got = r.of(&slow);
    assert_eq!(got.loading, Some(Loading::RequestsOpen));
    assert_eq!(got.next_change, Some(Duration::from_millis(2_100)));
    assert_eq!(
        r.of(&Measurements {
            newest_request_ms: Some(5_100),
            ..slow
        })
        .loading,
        None
    );
    // The busy and blank bounds stay `quiet_ms`.
    let busy = Measurements {
        document_ms: Some(5_100),
        ..read(|r| {
            r.unidled_work = true;
            r.busy_ms = 2_000;
        })
    };
    assert_eq!(r.of(&busy).loading, None);
    let blank = Measurements {
        document_ms: Some(5_100),
        ..read(|r| {
            r.content_characters = 20;
            r.since_work_ms = Some(2_000);
        })
    };
    assert_eq!(r.of(&blank).loading, None);
}

#[test]
fn a_page_past_the_most_documents_kept_navigating() {
    let r = ready();
    let of = |documents: u64| {
        r.kept_navigating(&Measurements {
            documents,
            ..at_rest()
        })
    };
    assert!(!of(20));
    assert!(of(21));
}

#[test]
fn a_main_thread_is_busy_until_idle_a_moment_after_its_work_or_busy_too_long() {
    let r = ready();
    let busy = read(|r| {
        r.unidled_work = true;
        r.busy_ms = 1_200;
        r.since_work_ms = Some(10);
    });
    let got = r.of(&busy);
    assert_eq!(got.loading, Some(Loading::Busy));
    assert_eq!(got.next_change, Some(Duration::from_millis(800)));
    // Busy 2 s on end: it never idles, and counts as idle.
    let long = read(|r| {
        r.unidled_work = true;
        r.busy_ms = 2_000;
        r.since_work_ms = Some(10);
    });
    assert_eq!(r.of(&long).loading, None);
    // Idle, but less than a moment after its last work.
    let just = read(|r| r.since_work_ms = Some(40));
    let got = r.of(&just);
    assert_eq!(got.loading, Some(Loading::Busy));
    assert_eq!(got.next_change, Some(Duration::from_millis(60)));
}

#[test]
fn a_blank_page_waits_for_its_last_work_to_be_quiet() {
    let r = ready();
    let blank = read(|r| {
        r.content_characters = 20;
        r.since_work_ms = Some(300);
    });
    assert_eq!(r.of(&blank).loading, Some(Loading::Blank));
    let quiet = read(|r| {
        r.content_characters = 20;
        r.since_work_ms = Some(2_000);
    });
    assert_eq!(r.of(&quiet).loading, None);
}

#[test]
fn an_unread_page_new_content_loaders_and_a_growing_dom_hold_it() {
    let r = ready();
    let of = |m: Measurements| r.of(&m).loading;
    assert_eq!(
        of(Measurements {
            unread: Some(true),
            ..at_rest()
        }),
        Some(Loading::Unread)
    );
    assert_eq!(of(read(|r| r.new_content = 3)), Some(Loading::NewContent));
    // Loaders the walk brought back stand for something only while a data request to the page's own
    // site is on its way, however old.
    let loaders = Measurements {
        requests_open: 1,
        own_data_open: 1,
        newest_request_ms: Some(5_000),
        ..read(|r| r.loaders = Loaders::BroughtBack(1))
    };
    assert_eq!(of(loaders.clone()), Some(Loading::LoadersInView));
    assert_eq!(
        of(Measurements {
            own_data_open: 0,
            ..loaders.clone()
        }),
        None,
        "another site's request"
    );
    assert_eq!(
        of(Measurements {
            reading: Some(read_at_rest()),
            ..loaders
        }),
        None,
        "loaders not brought back are the walk's to bring back"
    );
    // Loaders a page not laid out shows, while its own data is on its way and no list's next part
    // is held.
    let shown = Measurements {
        own_data_open: 1,
        ..read(|r| r.loaders = Loaders::Shown(1))
    };
    assert_eq!(of(shown.clone()), Some(Loading::LoadersShown));
    assert_eq!(
        of(Measurements {
            parts_held: 1,
            ..shown
        }),
        None
    );
    // A DOM that changed between the last two readings, whatever else.
    assert_eq!(
        of(read(|r| r.dom_growing = Some(true))),
        Some(Loading::DomGrowing)
    );
    assert_eq!(of(read(|r| r.dom_growing = Some(false))), None);
}

#[test]
fn what_held_a_page_is_read_as_measured() {
    let r = ready();
    let shown = Measurements {
        own_data_open: 1,
        ..read(|r| r.loaders = Loaders::Shown(2))
    };
    assert_eq!(
        r.read(Loading::LoadersShown, &shown),
        "loaders_shown 2, own_data_open 1, parts_held 0"
    );
    let unread = Measurements {
        unread: Some(true),
        reading: None,
        ..at_rest()
    };
    assert_eq!(r.read(Loading::Busy, &unread), "not read yet");
}

#[test]
fn a_reason_is_named_as_its_rule() {
    assert_eq!(Loading::RequestsOpen.rule(), "live-requests-open");
    assert_eq!(Loading::of_rule("live-blank"), Some(Loading::Blank));
    assert_eq!(Loading::of_rule("shell"), None);
}

/// A check is given `check_ms` from when it was found, and `check_more_ms` more while its vendor's
/// requests are on their way.
#[tokio::test(start_paused = true)]
async fn a_check_is_given_its_time_and_more_while_its_vendor_works() {
    let r = ready();
    let found = Instant::now();
    assert_eq!(
        r.check_over_at(found, false),
        found + Duration::from_secs(8)
    );
    assert_eq!(
        r.check_over_at(found, true),
        found + Duration::from_secs(16)
    );
}
