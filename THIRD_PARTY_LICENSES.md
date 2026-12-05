# Third-party licenses

The source distribution includes the following upstream code. The referenced license texts are included in the corresponding source directories.

| Component | Upstream | License and attribution |
| --- | --- | --- |
| Marked 18.4.0 | [markedjs/marked](https://github.com/markedjs/marked) | [MIT and bundled notices](crates/nr-gateway/assets/docs/LICENSE-marked). Copyright MarkedJS and Christopher Jeffrey. |
| DOMPurify 3.5.1 | [cure53/DOMPurify](https://github.com/cure53/DOMPurify) | [Apache-2.0](crates/nr-gateway/assets/docs/LICENSE-DOMPurify) or [MPL-2.0](crates/nr-gateway/assets/docs/LICENSE-DOMPurify-MPL). Copyright Cure53 and other contributors. |
| Patched chromey 3.0.0 | [spider-rs/chromey](https://github.com/spider-rs/chromey) | [MIT](packages/chromey-patches/chromey/LICENSE-MIT) or [Apache-2.0](packages/chromey-patches/chromey/LICENSE-APACHE). See [upstream and patch details](packages/chromey-patches/UPSTREAM.md). |

The API reference loads [Scalar](https://github.com/scalar/scalar) from jsDelivr using a pinned version and integrity hash. Cargo obtains the dependencies recorded in [Cargo.lock](Cargo.lock) under their upstream licenses. A distribution of compiled binaries needs to account for the dependencies included in that build.

Compose pulls separate images for [Lightpanda](https://github.com/lightpanda-io/browser), [Chromium Headless Shell](https://github.com/chromedp/docker-headless-shell), [Valkey](https://github.com/valkey-io/valkey), [Postgres](https://www.postgresql.org/about/licence/), and [RustFS](https://github.com/rustfs/rustfs). Their respective upstream distributions carry their own licenses and notices.
