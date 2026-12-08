# wreq: reports and fixes prepared for 0x676e67/wreq (not submitted)

This folder carries wreq at the unreleased revision the light scrapers are
pinned to, `cd76bcdf1307153de289d34e072528bdf0510a3b` of
https://github.com/0x676e67/wreq (the revision wreq-util `917d258` is built
against), with two fixes (`wreq/` is that revision with
`0001-tunnel-error-keeps-the-connect-status.patch` and
`0002-jar-gives-each-cookie-the-domain-it-is-stored-under.patch` applied;
its manifest lists no benches, tests or examples, which are not copied, nor
the profiles and the `[patch.crates-io]` a dependency's manifest cannot
set). The repository's workspace (`../../Cargo.toml`) uses it through
`[patch.crates-io]`; every workspace that builds wreq repeats the line (as
of 2026-12-08 only that one: the closed workspace builds no wreq).

To drop it: once the wreq the light scrapers are built on fixes both, point
the `wreq` line of `[patch.crates-io]` back at that revision, or remove it
with the move back to crates.io releases (see the `wreq` dependency's
comment in `../../Cargo.toml`), and remove this folder. A wreq fixes them
when:

- it tells the status an HTTP proxy answered a tunnel's `CONNECT` with when
  it did not open the tunnel (the first fix below, or an accessor of its
  own: the scrapers' adaptors then read that one);
- its `Jar` gives each cookie it holds with the domain it is stored under,
  a host-only cookie's host among them (the second fix below,
  `Jar::get_all_with_domain`, or a method of its own: the adaptors'
  `SessionJar::snapshot` then reads that one).

To rebuild `wreq/` from a revision: copy the crate from a checkout of it
(`src/`, `Cargo.toml`, `README.md`, `LICENSE`), remove the `[profile.*]`,
`[[bench]]`, `[[test]]`, `[[example]]` and `[patch.crates-io]` sections
from `Cargo.toml`, and inside it
`patch -p1 < 0001-tunnel-error-keeps-the-connect-status.patch`, then
`patch -p1 < 0002-jar-gives-each-cookie-the-domain-it-is-stored-under.patch`.

What follows are the issues and the pull request texts, for the owner to
file under their account if they decide to.

---

## Issue: a proxy's refused tunnel loses the status it was refused with

### Summary

When an HTTP proxy answers a tunnel's `CONNECT` with a status other than
`200` or `407`, the request fails with `tunnel error: unsuccessful` and
nothing else: the status is dropped (`TunnelError::TunnelUnsuccessful`
carries none, and the error type is not public). A caller cannot tell a
proxy that refuses the destination by its own rule (providers answer
`403` for a site they block) from a proxy whose gateway could not reach
the destination (`502`, `503`, `504`), though the two call for different
handling: the first is the proxy's policy for that site, the second the
site unreachable through that proxy at that moment.

### Reproduce

A proxy on loopback that answers any `CONNECT` with `502 Bad Gateway`:

```rust
let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
let port = listener.local_addr()?.port();
tokio::spawn(async move {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut buf = [0u8; 1024];
    let _ = stream.read(&mut buf).await;
    stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await.unwrap();
});
let client = wreq::Client::builder()
    .proxy(wreq::Proxy::all(format!("http://127.0.0.1:{port}"))?)
    .build()?;
let err = client.get("https://a.test/").send().await.unwrap_err();
// "... tunnel error: unsuccessful": the same for a 403.
println!("{err}");
```

### Fix

Keep the status on `TunnelError::TunnelUnsuccessful`, show it in its
message, and give it to callers through `Error::proxy_status`, as
`Error::status` gives a response's:

```diff
--- a/src/conn/proxy/tunnel.rs
+++ b/src/conn/proxy/tunnel.rs
-    TunnelUnsuccessful,
+    /// The proxy answered the `CONNECT` with this status, neither `200` nor
+    /// `407`: it did not open the tunnel.
+    TunnelUnsuccessful(Option<StatusCode>),
 ...
-                Some(_) | None => return Err(TunnelError::TunnelUnsuccessful),
+                code => {
+                    return Err(TunnelError::TunnelUnsuccessful(
+                        code.and_then(|code| StatusCode::from_u16(code).ok()),
+                    ));
+                }
 ...
+        if let TunnelError::TunnelUnsuccessful(Some(status)) = self {
+            return write!(f, "unsuccessful ({status})");
+        }
--- a/src/error.rs
+++ b/src/error.rs
+    /// Returns the status an HTTP proxy answered a tunnel's `CONNECT` with,
+    /// if the error is the proxy not opening the tunnel: `407` when it asked
+    /// for credentials, else the status it answered instead of `200`.
+    pub fn proxy_status(&self) -> Option<StatusCode> {
```

(the whole change is `0001-tunnel-error-keeps-the-connect-status.patch`).
With it the example above prints `tunnel error: unsuccessful (502 Bad
Gateway)`, and `err.proxy_status()` is `Some(StatusCode::BAD_GATEWAY)`;
a `407` gives `Some(StatusCode::PROXY_AUTHENTICATION_REQUIRED)` and any
other error `None`.

---

## Issue: a jar's host-only cookies lose the host they are stored under

### Summary

`Jar` stores each cookie under its domain, as the RFC 6265 storage model
does: a `Domain` cookie under its `Domain` attribute, a host-only cookie
under the host it was received from, the one host it is sent to.
`Jar::get_all` gives the cookies alone. A host-only cookie comes out with
its `Domain` attribute absent (rightly, so that importing it does not
broaden its scope), and so nothing tells its host. A caller that saves a
jar's cookies to set them elsewhere later (another client, a browser)
cannot say where a host-only cookie goes. It can only guess, asking
`Jar::matches` for each host it happens to know, and the guess is
ambiguous when one name and value is held on two hosts, or beside a
`Domain` cookie of the same name.

### Reproduce

```rust
let jar = wreq::cookie::Jar::default();
jar.add("sid=1", "https://a.example.com/");
jar.add("sid=1", "https://b.example.com/");
jar.add("sid=1; Domain=example.com", "https://a.example.com/");
for cookie in jar.get_all() {
    // Two print `sid None`: nothing says which is a.example.com's
    // and which b.example.com's.
    println!("{} {:?}", cookie.name(), cookie.domain());
}
```

### Fix

Give each cookie with the domain it is stored under,
`Jar::get_all_with_domain`; `get_all` is the same without the domain, so
the jar is read one way:

```diff
--- a/src/cookie/jar.rs
+++ b/src/cookie/jar.rs
     pub fn get_all(&self) -> impl Iterator<Item = Cookie<'static>> {
+        self.get_all_with_domain().map(|(_, cookie)| cookie)
+    }
+
+    /// Returns all unexpired cookies in the jar, each with the domain it is stored under.
 ...
+    pub fn get_all_with_domain(&self) -> impl Iterator<Item = (String, Cookie<'static>)> {
 ...
-            .values()
-            .flat_map(|path_map| {
+            .iter()
+            .flat_map(|(domain, path_map)| {
```

(the whole change, with its test, is
`0002-jar-gives-each-cookie-the-domain-it-is-stored-under.patch`). With it
the example's cookies come as `("a.example.com", sid)`,
`("b.example.com", sid)` and `("example.com", sid)`, in the order they were
made; the first two keep no `Domain` attribute, which is how a host-only
cookie is still told.
