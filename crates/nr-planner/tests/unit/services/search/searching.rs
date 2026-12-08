//! A search's pages, one at a time.

use uuid::Uuid;

use super::*;
use crate::services::search::engines;
use crate::services::search::engines::{Form, Next};
use crate::services::search::sample::{hit, search_of};

fn bing() -> &'static Engine {
    engines::named("bing").unwrap()
}

/// Results `from..to`, each at its own address.
fn hits(from: u32, to: u32) -> Vec<Hit> {
    (from..to)
        .map(|n| hit(&format!("https://r{n}.example/"), &format!("R{n}"), ""))
        .collect()
}

/// A page collected listing `hits`, saying nothing of the page after it.
fn collected(hits: Vec<Hit>) -> Page {
    Page::Collected(hits, Form::new())
}

/// The offset of the next page asked, if any.
fn at(next: Option<Next>) -> Option<u32> {
    next.map(|next| next.offset)
}

/// A search asking its page at `offset`.
fn asking(searching: &mut Searching, n: u128, offset: u32) {
    searching.ask(Uuid::from_u128(n), offset);
}

#[test]
fn the_next_page_is_asked_while_the_list_is_short_and_the_last_page_brought_new_results() {
    let request = search_of("rust", "bing", 15);
    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    assert!(searching.is_open(Uuid::from_u128(1)));
    let next = searching.take(bing(), &request, collected(hits(0, 10)));
    assert_eq!(
        next,
        Some(Next {
            offset: 10,
            url: "https://www.bing.com/search?q=rust&first=11".to_owned()
        })
    );
    assert!(!searching.waits());
    asking(&mut searching, 2, 10);
    // Its results past the limit are left out, and it is over.
    assert_eq!(
        searching.take(bing(), &request, collected(hits(10, 20))),
        None
    );
    let Over::Delivered {
        delivered: results,
        words,
    } = searching.close(None)
    else {
        panic!("not listed");
    };
    let results = results.into_hits();
    assert_eq!(results, hits(0, 15));
    assert_eq!(words, "15 results");
}

#[test]
fn a_page_that_brings_nothing_new_ends_it_the_same_address_listed_once() {
    let request = search_of("rust", "bing", 50);
    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    let mut first = hits(0, 3);
    first.push(hit("https://r0.example/", "again", ""));
    assert_eq!(
        at(searching.take(bing(), &request, collected(first))),
        Some(10)
    );
    asking(&mut searching, 2, 10);
    assert_eq!(
        searching.take(bing(), &request, collected(hits(0, 3))),
        None
    );
    let Over::Delivered {
        delivered: results, ..
    } = searching.close(None)
    else {
        panic!("not listed");
    };
    let results = results.into_hits();
    assert_eq!(results, hits(0, 3));
}

#[test]
fn it_reads_no_more_pages_than_twice_those_its_limit_fills() {
    let request = search_of("rust", "bing", 10);
    assert_eq!(most_pages(&request), 2);
    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    assert_eq!(
        at(searching.take(bing(), &request, collected(hits(0, 4)))),
        Some(10)
    );
    asking(&mut searching, 2, 10);
    assert_eq!(
        searching.take(bing(), &request, collected(hits(4, 8))),
        None,
        "two pages read"
    );
    assert_eq!(most_pages(&search_of("rust", "bing", 50)), 10);
    // DuckDuckGo's pages after the first hold fifteen.
    assert_eq!(most_pages(&search_of("rust", "duckduckgo", 10)), 2);
    assert_eq!(most_pages(&search_of("rust", "duckduckgo", 30)), 6);
    assert_eq!(most_pages(&search_of("rust", "duckduckgo", 50)), 8);
    assert_eq!(most_pages(&search_of("rust", "an-api", 50)), 1);
}

#[test]
fn a_page_its_engine_names_no_next_of_is_the_last_saying_why() {
    let duckduckgo = engines::named("duckduckgo").unwrap();
    let request = search_of("rust", "duckduckgo", 30);
    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    let form = Form::from([
        ("next_s".to_owned(), "10".to_owned()),
        ("next_dc".to_owned(), "11".to_owned()),
        ("next_vqd".to_owned(), "4-1".to_owned()),
    ]);
    let next = searching
        .take(duckduckgo, &request, Page::Collected(hits(0, 10), form))
        .unwrap();
    assert_eq!(next.offset, 10);
    asking(&mut searching, 2, next.offset);
    // Its second page has no Next form: the search ends with what it has.
    assert_eq!(
        searching.take(duckduckgo, &request, collected(hits(10, 25))),
        None
    );
    let Over::Delivered {
        delivered: results,
        words,
    } = searching.close(None)
    else {
        panic!("not listed");
    };
    let results = results.into_hits();
    assert_eq!(results.len(), 25);
    assert_eq!(
        words,
        "25 results; no page after the last read: the page has no Next form with its vqd: it is the last"
    );
}

#[test]
fn a_first_page_with_no_result_is_a_search_that_found_none() {
    let request = search_of("rust", "bing", 10);
    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    assert_eq!(
        searching.take(bing(), &request, collected(Vec::new())),
        None
    );
    assert_eq!(
        searching.close(None),
        Over::Delivered {
            delivered: Results::default(),
            words: "0 results".to_owned()
        }
    );
}

#[test]
fn its_first_page_not_collected_fails_it_a_later_one_ends_it_with_what_it_got() {
    let request = search_of("rust", "bing", 30);
    let refused = Failure::new(FailureReason::Blocked, "the site refused the visitor");
    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    assert_eq!(
        searching.take(bing(), &request, Page::Failed(refused.clone())),
        None
    );
    let Over::Failed(failure) = searching.close(None) else {
        panic!("not failed");
    };
    assert_eq!(
        failure.message,
        "the result page was not collected: the site refused the visitor"
    );
    assert_eq!(failure.reason, FailureReason::Blocked);

    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    searching.take(bing(), &request, collected(hits(0, 10)));
    asking(&mut searching, 2, 10);
    assert_eq!(
        searching.take(bing(), &request, Page::Failed(refused)),
        None
    );
    let Over::Delivered {
        delivered: results,
        words,
    } = searching.close(None)
    else {
        panic!("not listed");
    };
    let results = results.into_hits();
    assert_eq!(results.len(), 10);
    assert_eq!(
        words,
        "10 results; the result page at 10 was not collected: the site refused the visitor"
    );
}

#[test]
fn cut_it_closes_with_what_it_got_and_fails_with_no_page_collected() {
    let cut = Cut {
        why: "its task's time ran out (120000 ms)".to_owned(),
        reason: FailureReason::Timeout,
    };
    let request = search_of("rust", "bing", 30);
    let mut searching = Searching::default();
    asking(&mut searching, 1, 0);
    let Over::Failed(failure) = searching.clone().close(Some(&cut)) else {
        panic!("not failed");
    };
    assert_eq!(
        (failure.reason, failure.message.as_str()),
        (
            FailureReason::Timeout,
            "the result page was not collected: its task's time ran out (120000 ms)"
        )
    );
    searching.take(bing(), &request, collected(hits(0, 10)));
    asking(&mut searching, 2, 10);
    let Over::Delivered { words, .. } = searching.close(Some(&cut)) else {
        panic!("not listed");
    };
    assert_eq!(
        words,
        "10 results; its task's time ran out (120000 ms), 1 pages still out"
    );
}

#[test]
fn results_list_each_address_once_up_to_the_limit() {
    let mut results = Results::default();
    let mut first = hits(0, 3);
    first.push(hit("https://r0.example/", "again", ""));
    assert_eq!(results.add(first, 5), 3, "the same address once");
    assert_eq!(
        results.add(hits(2, 6), 5),
        2,
        "the new ones, up to the limit"
    );
    assert_eq!(results.into_hits(), hits(0, 5));
}
