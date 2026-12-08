//! What every parent shares: the traffic a task of each type may spend.

use nr_shared::model::{SitemapUse, TaskTypeSpec};
use nr_shared::tasks::TRAFFIC_LIMIT_BYTES;

use super::*;
use crate::services::site_walk::sample::{crawl_of, map_of};

#[test]
fn a_parents_traffic_is_a_page_it_may_fetch_each() {
    let limit = |kind: &TaskTypeSpec| traffic_limit(kind);
    assert_eq!(limit(&TaskTypeSpec::Scrape), TRAFFIC_LIMIT_BYTES);
    assert_eq!(
        limit(&TaskTypeSpec::Crawl(crawl_of(10, 2, SitemapUse::Include))),
        10 * TRAFFIC_LIMIT_BYTES
    );
    assert_eq!(
        limit(&TaskTypeSpec::Map(map_of(10, SitemapUse::Include))),
        51 * TRAFFIC_LIMIT_BYTES
    );
}

/// The traffic each of `children` was given.
fn given(children: &[TaskSpec]) -> Vec<u64> {
    children
        .iter()
        .map(|child| child.traffic_limit_bytes)
        .collect()
}

/// `turned`'s state and children, the parent read again after it as the next pick reads it.
fn read_after(mut read: TaskSnapshot, turned: Turned) -> (TaskSnapshot, Vec<TaskSpec>) {
    let Turned::Write {
        plan,
        state,
        children,
        ..
    } = turned
    else {
        panic!("not going on");
    };
    read.plan = Some(plan);
    read.parent_state = Some(state);
    (read, children)
}

/// A child of `spec` asked at `addr` for the text alone.
fn asked<'a>(spec: &TaskSpec, making: &Making, addr: &'a Addr) -> Child<'a> {
    Child::of(
        spec,
        making.new_id(),
        addr,
        vec![crate::services::parent::sample::TEXT],
        Selectors::default(),
    )
}

#[test]
fn the_open_children_share_what_is_left_of_the_parents_traffic() {
    use crate::services::parent::sample::{T0, TEXT, collected, making, parent, snapshot};

    let making = making();
    let spec = parent(
        TaskId::from_u128(1),
        "https://example.com/",
        TaskTypeSpec::Crawl(crawl_of(2, 2, SitemapUse::Skip)),
    );
    let addr = |path: &str| Addr {
        url: format!("https://example.com{path}"),
        identity: format!("example.com{path}"),
        origin: "https://example.com".to_owned(),
    };
    let [a, b, c, d] = ["/a", "/b", "/c", "/d"].map(addr);
    let later = addr("/e");
    let ask = |addr| asked(&spec, &making, addr);
    let read = snapshot(spec.clone());

    // One child alone is given a page's traffic at most, though two pages' are left.
    let (mut turn, _) = Turn::begin::<u8>(&read, T0).unwrap();
    assert_eq!(
        given(&turn.make(&making, vec![ask(&a)])),
        [TRAFFIC_LIMIT_BYTES]
    );

    // Four children share the two pages' traffic.
    let (mut turn, kept) = Turn::begin::<u8>(&read, T0).unwrap();
    assert_eq!(kept, None);
    let made = turn.make(&making, vec![ask(&a), ask(&b), ask(&c), ask(&d)]);
    let quarter = 2 * TRAFFIC_LIMIT_BYTES / 4;
    assert_eq!(given(&made), [quarter; 4]);
    let (mut read, _) = read_after(read.clone(), turn.goes(&0u8, made.clone(), None).unwrap());

    // With all of it held by the open children, a child made now is given none.
    let (mut turn, kept) = Turn::begin::<u8>(&read, T0 + 1).unwrap();
    assert_eq!(kept, Some(0));
    assert_eq!(given(&turn.make(&making, vec![ask(&later)])), [0]);

    // One ended, having spent 1,000 bytes: what it held, less those, is a new child's.
    read.child_ends = vec![collected(made[0].id, &a.url, None, &[TEXT])];
    read.traffic_bytes = 1_000;
    let (mut turn, _) = Turn::begin::<u8>(&read, T0 + 2).unwrap();
    let left = 2 * TRAFFIC_LIMIT_BYTES - 1_000 - 3 * quarter;
    assert_eq!(given(&turn.make(&making, vec![ask(&later)])), [left]);
}
