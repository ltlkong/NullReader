//! What judging a document takes in memory beyond the document's own
//! chunks, which the caller holds anyway: the most allocated at one time
//! while it is held and judged, as a scraper does it.

use bytes::Bytes;
use nr_scraper::judge::{DocumentKind, Reply, Unjudged};
use nr_testing::alloc::Counting;

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[tokio::test]
#[ignore = "a measurement: set NR_DETECT_BENCH_HTML"]
async fn most_memory_judging_a_document_takes() {
    let path = std::env::var("NR_DETECT_BENCH_HTML").expect("NR_DETECT_BENCH_HTML");
    let html = std::fs::read(path).unwrap();
    let chunks: Vec<Bytes> = html.chunks(16 << 10).map(Bytes::copy_from_slice).collect();
    let judge = nr_testing::judge::base();
    let headers = http::HeaderMap::new();
    // Once before measuring: what the first judging sets up for all.
    for measured in [false, true] {
        let mut body = futures::stream::iter(chunks.iter().cloned().map(Ok::<_, Unjudged>));
        let before = Counting::most_from_now();
        let reply = Reply {
            status: 200,
            headers: &headers,
            asked_url: "https://shop.example/item/1",
            final_url: "https://shop.example/item/1",
        };
        let judged = judge
            .hold(reply, Some(DocumentKind::Sent), &mut body)
            .await
            .unwrap();
        let held = judged.held.bytes();
        let rule = judged.held.judgement.map(|j| j.rule);
        if measured {
            println!(
                "{} bytes: {} bytes more at most (judged at {held} bytes: {})",
                html.len(),
                Counting::most() - before,
                rule.as_deref().unwrap_or("whole"),
            );
        }
    }
}

#[test]
#[ignore = "a measurement: set NR_BLOCK_LISTS"]
fn what_the_block_lists_take_compiled() {
    let dir = std::env::var("NR_BLOCK_LISTS").expect("NR_BLOCK_LISTS");
    let mut texts = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        texts.push((path.display().to_string(), text));
    }
    let read: usize = texts.iter().map(|(_, t)| t.len()).sum();
    let before = Counting::most_from_now();
    let started = tokio::time::Instant::now();
    let lists = nr_shared::seed::fetched::Compiled::<nr_scraper::judge::BlockLists>::of(&texts);
    let took = started.elapsed();
    let held = Counting::bytes() - before;
    let most = Counting::most() - before;
    println!(
        "{} lists, {read} bytes of text: compiled in {took:?}, {held} bytes held \
         ({most} at most while compiling)",
        texts.len()
    );
    std::hint::black_box(lists);
}
