use bytes::Bytes;
use http::HeaderMap;

use super::sample::{judge, new, seed};
use super::*;
use crate::judge::judging::hold;

/// The single pass and the judging of a document, as a scraper makes them.
#[test]
#[ignore = "a benchmark: set NR_DETECT_BENCH_HTML"]
fn bench_inspect_and_judge() {
    let path = std::env::var("NR_DETECT_BENCH_HTML").expect("NR_DETECT_BENCH_HTML");
    let html = std::fs::read(path).unwrap();
    let chunks: Vec<Bytes> = html.chunks(16 << 10).map(Bytes::copy_from_slice).collect();
    let rules = seed();
    let headers = HeaderMap::new();
    let hold_bytes = crate::judge::Limits::default().hold_bytes;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let runs = 300;
    let mut judged_at = 0;
    let mut times = Vec::with_capacity(runs);
    // Inside the runtime throughout, as a scraper is.
    runtime.block_on(async {
        for _ in 0..runs {
            let started = tokio::time::Instant::now();
            let mut inspector = new(&rules);
            let mut judge = judge(&rules, 200, &headers);
            let mut body = futures::stream::iter(chunks.iter().cloned().map(Ok::<_, Unjudged>));
            let held = hold(&mut body, &mut inspector, &mut judge, hold_bytes)
                .await
                .unwrap();
            judged_at = held.bytes();
            std::hint::black_box(held);
            times.push(started.elapsed());
        }
    });
    times.sort();
    println!(
        "{} bytes: p50 {:?}, best {:?}, mean {:?} per document (judged at {judged_at} bytes)",
        html.len(),
        times[runs / 2],
        times[0],
        times.iter().sum::<std::time::Duration>() / runs as u32
    );
}
