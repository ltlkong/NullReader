# Third-party licenses

NullReader's original code is licensed under Apache-2.0. Third-party components retain their own terms.

## Compiled dependencies

The [Rust and native dependency notices](licenses/RUST-NOTICES.txt) include package versions, corresponding source archives or revisions, and license and notice texts for the locked Linux builds on x86-64 and ARM64. In the Docker image, read `/usr/share/doc/nullreader/licenses/RUST-NOTICES.txt`.

| Component | License and corresponding source |
| --- | --- |
| Brave adblock-rust (`adblock` 0.13.6) | MPL-2.0. NullReader compiles the unmodified crate into the scraper and parser binaries. [Exact crate source with license](https://static.crates.io/crates/adblock/adblock-0.13.6.crate) · [Upstream tag](https://github.com/brave/adblock-rust/tree/v0.13.6) |
| `cssparser`, `cssparser-macros`, `selectors` and `dtoa-short` | MPL-2.0. The [notice index](licenses/RUST-NOTICES.txt) links the exact source archive for every version used. |
| BoringSSL from `btls-sys` | The notice bundle includes the native library's license text and third-party notices. [Pinned upstream source](https://github.com/google/boringssl/tree/f1f2556a5dfa59e147d9d47279cc3f7f8a18b433) |
| AWS-LC from `aws-lc-sys` 0.47.0 | The notice bundle includes the upstream license and its third-party terms. [Exact crate source](https://static.crates.io/crates/aws-lc-sys/aws-lc-sys-0.47.0.crate) |

## Bundled source and web assets

| Component | Upstream | License and attribution |
| --- | --- | --- |
| Marked 18.4.0 | [markedjs/marked](https://github.com/markedjs/marked) | [MIT and bundled notices](crates/nr-gateway/assets/docs/LICENSE-marked). Copyright MarkedJS and Christopher Jeffrey. |
| DOMPurify 3.5.1 | [cure53/DOMPurify](https://github.com/cure53/DOMPurify) | NullReader distributes this asset under the [Apache-2.0](crates/nr-gateway/assets/docs/LICENSE-DOMPurify) option. Upstream also offers [MPL-2.0](crates/nr-gateway/assets/docs/LICENSE-DOMPurify-MPL). Copyright Cure53 and other contributors. |
| Patched chromey 3.0.0 | [spider-rs/chromey](https://github.com/spider-rs/chromey) | [MIT](packages/chromey-patches/chromey/LICENSE-MIT) or [Apache-2.0](packages/chromey-patches/chromey/LICENSE-APACHE). See [upstream and patch details](packages/chromey-patches/UPSTREAM.md). |
| Patched pdf-inspector 1.27.2 | [firecrawl/pdf-inspector](https://github.com/firecrawl/pdf-inspector) | [MIT](packages/pdf-inspector-patches/pdf-inspector/LICENSE). Copyright Firecrawl. See [upstream and patch details](packages/pdf-inspector-patches/UPSTREAM.md). |
| Patched wreq 0.16.1 (revision `cd76bcd`) | [0x676e67/wreq](https://github.com/0x676e67/wreq) | [Apache-2.0](packages/wreq-patches/wreq/LICENSE). See [upstream and patch details](packages/wreq-patches/UPSTREAM.md). |

The API reference loads [Scalar](https://github.com/scalar/scalar) from jsDelivr using a pinned version and integrity hash.

## Filter subscriptions

The Worker downloads these subscriptions at runtime and caches their source text in the deployment's task coordinator. The source and image contain the subscription URLs and NullReader's own rules.

| Subscription | Attribution and terms |
| --- | --- |
| EasyList, EasyPrivacy, EasyList Cookies, Newsletters, Notifications and Chat | The EasyList authors. GPL-3.0-or-later or CC BY-SA 3.0 or later, subject to exceptions in the supplied list. The defaults fetch mirrors hosted by Ghostery and uBlock Origin. [EasyList licenses](https://easylist.to/pages/licence.html) |
| Peter Lowe's ad and tracking server list | Peter Lowe. The default fetches the Ghostery mirror. See the [upstream publication and usage terms](https://pgl.yoyo.org/adservers/). |

## Container packages

Compose pulls separate images for [Lightpanda](https://github.com/lightpanda-io/browser), [Chromium Headless Shell](https://github.com/chromedp/docker-headless-shell), [Valkey](https://github.com/valkey-io/valkey), [Postgres](https://www.postgresql.org/about/licence/), and [RustFS](https://github.com/rustfs/rustfs). Their respective upstream distributions carry their own licenses and notices.

The optional `moli` Compose profile builds a small image from [moli](https://github.com/lexmount/moli)'s release binary (Apache-2.0, `deploy/moli/Dockerfile`); the image keeps moli's license texts under `/usr/share/doc/moli/`.

Studio's image (`nullreader/studio`) runs on the official [nginx](https://nginx.org/LICENSE) Alpine image, which keeps its licenses under `/usr/share/licenses/`. It serves Studio's build, which bundles npm packages under their own licenses (almost all MIT; the others ISC, BSD-2-Clause, 0BSD, Apache-2.0 and BlueOak-1.0.0): `/usr/share/doc/nullreader-studio/THIRD_PARTY_NOTICES.txt` lists each package with its version, its license and the license texts it ships, and `/usr/share/doc/nullreader-studio/SYSTEM-PACKAGES.txt` each Alpine package installed, with its version and license.

The NullReader image includes Debian base packages. Their notices reside under `/usr/share/doc/<package>/copyright`. The `/usr/share/doc/nullreader/licenses/SYSTEM-PACKAGES.tsv` inventory records each installed binary package, version, source package, and source version for lookup in the [Debian source archive](https://sources.debian.org/) and [Debian snapshots](https://snapshot.debian.org/).
