# Local load benchmarks

These measurements come from development runs on December 3, 2026, using a local origin. The machine was an Apple M5 Pro Mac with 48 GB of memory, running Docker.

## Results

The origin served a 387-byte page, the same page with a 500 ms response delay, and a page of about 880 KB. Each cell represents one run, with zero request failures in the runs shown. Throughput is in requests per second and p50 latency is in milliseconds.

| Page | **NullReader** | Firecrawl | Crawl4AI |
|---|---:|---:|---:|
| Small page, 128 at once | **732 rps** · p50 165 | 21 rps · p50 6,105 | 25 rps · p50 4,645 |
| Same page, 500 ms delay, 128 at once | **187 rps** · p50 612 | 14 rps · p50 7,930 | 11 rps · p50 10,922 |
| Large page (880 KB), 64 at once | **205 rps** · p50 293 | 2.5 rps · p50 23,837 | 2.3 rps · p50 26,101 |

<details>
<summary>Limits of this load test</summary>

- In the sampled tasks, every NullReader request used the light scraper and local egress without escalating to the full-browser route. The measurements cover the gateway, planner, scraper, store, and parser with a local origin.
- The large fixture was cleaned of external host references.
- On the large page, Firecrawl and Crawl4AI were stopped at 64 because p50 passed 20 s. NullReader went on to 128 and 256 with 0 failures, but its throughput fell to 34 and 62 rps (CPU and storage bound, CPU near 12 cores).
- NullReader held about 8 to 9 GB of memory at its peak in these runs.
- Repeated three-round runs of NullReader varied a lot (87.8, 9 and 77.2 requests per second in three rounds of one small-page scenario), so a single median does not describe the best case or the worst. At about 1,000 simultaneous connections the gateway's port saw connection resets (55 of the requests in that test); the cause is not established. Firecrawl saw resets there too (26).
- Crawl4AI needed its internal-URL guard and its rate limit relaxed to reach a local origin.

</details>
