//! A crawl's frontier ordering cases.

use super::*;

fn addr(path: &str) -> Addr {
    Addr {
        url: format!("https://example.com{path}"),
        identity: format!("example.com{path}"),
        origin: "https://example.com".to_owned(),
    }
}

/// Takes every address of the frontier, `most` at a time, as a crawl does.
fn take_all(frontier: &mut Frontier, most: usize) -> Vec<String> {
    let mut taken = Vec::new();
    loop {
        let next = frontier.take_first(most, |_| true);
        if next.is_empty() {
            return taken;
        }
        taken.extend(
            next.into_iter()
                .map(|entry| entry.addr.url.replace("https://example.com", "")),
        );
    }
}

#[test]
fn addresses_found_in_several_batches_are_taken_in_the_order_asked() {
    let mut frontier = Frontier::default();
    // The later batches hold addresses asked before some found earlier.
    let batches: [&[(&str, u32, FoundBy)]; 3] = [
        &[
            ("/f1", 1, FoundBy::FooterLink),
            ("/s1", 1, FoundBy::Sitemap),
            ("/d2", 2, FoundBy::Link),
            ("/f2", 1, FoundBy::FooterLink),
        ],
        &[
            ("/l1", 1, FoundBy::Link),
            ("/s2", 1, FoundBy::Sitemap),
            ("/d3", 3, FoundBy::Link),
        ],
        &[("/l2", 1, FoundBy::Link), ("/s3", 1, FoundBy::Sitemap)],
    ];
    for batch in batches {
        for &(path, depth, by) in batch {
            frontier.note(&addr(path), depth, by);
        }
    }
    assert_eq!(
        take_all(&mut frontier, 2),
        [
            "/l1", "/l2", "/s1", "/s2", "/s3", "/f1", "/f2", "/d2", "/d3"
        ]
    );
}

#[test]
fn one_found_again_a_better_way_goes_by_its_new_standing() {
    let mut frontier = Frontier::default();
    for path in ["/s1", "/s2", "/s3", "/s4", "/s5"] {
        frontier.note(&addr(path), 1, FoundBy::Sitemap);
    }
    // A page links to the last the sitemap listed: it is asked first.
    frontier.note(&addr("/s5"), 1, FoundBy::Link);
    assert_eq!(
        take_all(&mut frontier, 1),
        ["/s5", "/s1", "/s2", "/s3", "/s4"]
    );
}

#[test]
fn the_more_pages_link_to_an_address_the_sooner_and_its_shortest_way_counts() {
    let mut frontier = Frontier::default();
    frontier.note(&addr("/a"), 2, FoundBy::Link);
    frontier.note(&addr("/b"), 2, FoundBy::Link);
    frontier.note(&addr("/b"), 2, FoundBy::Link);
    frontier.note(&addr("/c"), 2, FoundBy::Link);
    frontier.note(&addr("/c"), 1, FoundBy::FooterLink);
    assert_eq!(frontier.len(), 3);
    assert_eq!(take_all(&mut frontier, 10), ["/c", "/b", "/a"]);
}

#[test]
fn taking_stops_at_the_first_held_back() {
    let mut frontier = Frontier::default();
    frontier.note(&addr("/l"), 1, FoundBy::Link);
    frontier.note(&addr("/f"), 1, FoundBy::FooterLink);
    frontier.note(&addr("/d"), 2, FoundBy::Link);
    assert_eq!(frontier.ahead_of_sitemaps(), 2);
    let taken = frontier.take_first(10, |entry| !entry.stands_behind_sitemaps());
    assert_eq!(taken.len(), 1);
    assert!(frontier.contains("example.com/f"));
    assert!(!frontier.contains("example.com/l"));
}

#[test]
fn it_is_kept_and_read_back_in_its_order() {
    let mut frontier = Frontier::default();
    frontier.note(&addr("/f"), 1, FoundBy::FooterLink);
    frontier.note(&addr("/s"), 1, FoundBy::Sitemap);
    frontier.note(&addr("/l"), 1, FoundBy::Link);
    let kept = serde_json::to_string(&frontier).unwrap();
    let mut back: Frontier = serde_json::from_str(&kept).unwrap();
    assert_eq!(back, frontier);
    // Turns go on from where they were.
    back.note(&addr("/l2"), 1, FoundBy::Link);
    assert_eq!(take_all(&mut back, 10), ["/l", "/l2", "/s", "/f"]);
}
