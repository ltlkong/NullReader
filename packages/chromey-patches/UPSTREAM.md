# chromey: reports and fixes prepared for spider-rs/chromey (not submitted)

This folder carries chromey 3.0.0 with two fixes (`chromey/` is the
crates.io release with `0001-handler-run-sends-page-navigate-once.patch` and
`0002-connection-writes-a-command-however-large.patch` applied; its manifest
lists no examples, tests or benches, which are not copied). Every workspace
that builds chromey uses it through `[patch.crates-io]` in its `Cargo.toml`
(the repository's, `../../Cargo.toml`, and each workspace built on its
crates).

To drop it: once a chromey release fixes both, remove the `chromey` line of
`[patch.crates-io]` from each of those workspaces and this folder, and move
`chromey` in `[workspace.dependencies]` of `../../Cargo.toml` to that
release. A release fixes them when:

- it sends one `Page.navigate` per navigation from `Handler::run` (its
  `TargetEvent::Command` branch no longer submits the navigation itself;
  the first issue's test passes);
- its `Connection::connect_with_retries_and_headers` (`src/conn.rs`) no
  longer caps `max_write_buffer_size` below the largest command a page
  sends, or caps it not at all (`cdp-pilot`'s
  `tests/unit/browser/connection.rs` passes on it).

To rebuild `chromey/` from a release: copy the crate from the cargo registry
(`src/`, `build.rs`, `Cargo.toml`, `README.md`, the two licences), remove its
`[[example]]`, `[[test]]` and `[[bench]]` sections from `Cargo.toml`, and
inside it `patch -p1 < 0001-handler-run-sends-page-navigate-once.patch`,
then `patch -p1 < 0002-connection-writes-a-command-however-large.patch`.

What follows are the issues and the pull request texts, for the owner to
file under their account if they decide to.

---

## Issue: `Handler::run` sends every `Page.navigate` twice

### Summary

When the handler is driven with `Handler::run()` (instead of polling it as a
`Stream`), every `Page::goto` / `Page.navigate` command goes to the browser
twice: once as sent by the page, and once more, with `frameId` added, from
the frame manager's navigation queue. Chrome starts the first navigation and
replaces it with the second. Locally this is invisible; over a slow link or
proxy the first navigation's request can already have reached the site when
it is aborted, so the site sees the page requested twice (and an aborted
request), and every navigation pays for two.

The `Stream` path sends it once. The parallel handler
(`handler/parallel/session.rs`, `submit_navigation_command`) has the same
pattern as `Handler::run` (goto queued and the command sent directly); it is
not covered by the test or the fix below.

### Reproduce

With the crate's own CDP mock, as `tests/navigate_once.rs` (and a
`[[test]]` entry for it):

```rust
#[path = "support/cdp_mock.rs"]
mod cdp_mock;

use std::time::Duration;

use chromey::handler::HandlerConfig;
use chromey::Browser;
use futures_util::StreamExt;
use tokio::time::timeout;

/// One `page.goto` puts one `Page.navigate` on the wire, whichever way the
/// handler is driven.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn goto_sends_one_page_navigate() {
    for poll_as_stream in [false, true] {
        let mut mock = cdp_mock::CdpMock::spawn().await;
        let cfg = HandlerConfig {
            request_timeout: Duration::from_secs(3),
            ..Default::default()
        };
        let (browser, handler) = Browser::connect_with_config(mock.ws_url(), cfg)
            .await
            .expect("connect to mock");
        if poll_as_stream {
            tokio::spawn(async move {
                let mut handler = handler;
                while handler.next().await.is_some() {}
            });
        } else {
            tokio::spawn(handler.run());
        }
        let page = browser.new_page("about:blank").await.expect("new_page");
        mock.clear_navigate_params();
        let _ = timeout(Duration::from_secs(2), page.goto("https://example.test/")).await;
        let sent = mock.drain_navigate_params();
        assert_eq!(
            sent.len(),
            1,
            "{}: Page.navigate sent {} times: {sent:?}",
            if poll_as_stream { "Stream" } else { "Handler::run" },
            sent.len()
        );
    }
}
```

On 3.0.0 (and `main` at bc29172e):

```text
assertion `left == right` failed: Handler::run: Page.navigate sent 2 times:
[Object {"url": String("https://example.test/")},
 Object {"frameId": String("frame-session-00000001"), "url": String("https://example.test/")}]
```

Against a real Chrome the same shows on the wire (a logging proxy in front of
the DevTools port; two `Page.navigate` 1 ms apart for each `goto`, the first
without `frameId`).

### Cause

`Handler::run`, `src/handler/mod.rs`, the `TargetEvent::Command` branch for a
navigation command:

```rust
target.goto(FrameRequestedNavigation::new(nav_id, req.clone(), self.config.request_timeout));
if let Ok(call_id) = ws_submit!(req.method.clone(), req.session_id, req.params) {
    self.pending_commands.insert(call_id, (PendingRequest::Navigate(nav_id), req.method, now));
}
```

`Target::goto` -> `FrameManager::navigate_frame` does not only register a
watcher: it queues the request (`pending_navigations`), and
`FrameManager::poll` later hands it back as
`FrameEvent::NavigationRequest`, which `Handler::run` submits in its
`TargetEvent::NavigationRequest` branch. So the command goes out once from
here and once from the queue. The `Stream` path (`on_target_message`) only
calls `target.goto` and relies on the queue, so it sends it once.

### Fix

Only queue the navigation in `Handler::run`, as the `Stream` path does. The
frame manager then sends it once, with the frame id set, and the
navigation's deadline starts when it is actually sent:

```diff
--- a/src/handler/mod.rs
+++ b/src/handler/mod.rs
@@ -877,19 +877,17 @@
                                 if msg.is_navigation() {
                                     let (req, tx) = msg.split();
                                     let nav_id = self.next_navigation_id();
+                                    // Only queued, as `on_target_message` does
+                                    // on the `Stream` path: the frame manager
+                                    // sends it once, with the frame id set, as
+                                    // `TargetEvent::NavigationRequest` below.
+                                    // Sending it here as well put every
+                                    // `Page.navigate` on the wire twice.
                                     target.goto(FrameRequestedNavigation::new(
                                         nav_id,
-                                        req.clone(),
+                                        req,
                                         self.config.request_timeout,
                                     ));
-                                    if let Ok(call_id) =
-                                        ws_submit!(req.method.clone(), req.session_id, req.params)
-                                    {
-                                        self.pending_commands.insert(
-                                            call_id,
-                                            (PendingRequest::Navigate(nav_id), req.method, now),
-                                        );
-                                    }
                                     self.navigations.insert(
                                         nav_id,
                                         NavigationRequest::Navigate(
```

With it the test above passes for both handler forms, and
`navigate_fail_fast` and `navigate_deadline` still pass. One behaviour
changes with it, the same the `Stream` path already has: a navigation asked
of a target whose main frame is not known yet is not sent (it was sent
directly before, without `frameId`). `Browser::new_page` returns a page only
after its frame tree is known, so this does not arise for pages it creates.

---

## Issue: a command larger than 4 MiB ends the connection's writer

### Summary

`Connection::connect_with_retries_and_headers` (`src/conn.rs`) sets
`config.max_write_buffer_size = 4 * 1024 * 1024`. tungstenite refuses to
buffer a frame that would take its write buffer past that
(`Error::WriteBufferFull`), so any one command larger than 4 MiB fails to
be written. The background writer (`ws_write_loop`) returns that error and
ends, and every later command on the connection fails with "channel
closed": the browser connection is lost. A `Fetch.fulfillRequest` carrying
a body of about 3 MiB or more (as base64, a third larger) is enough;
`Page.addScriptToEvaluateOnNewDocument` or `Runtime.evaluate` with a large
script are others.

tungstenite's own default is `usize::MAX`; its documentation says the
limit "should always be at least `write_buffer_size` + 1 message", and a
CDP client cannot bound the size of the commands its callers send.

### Reproduce

A WebSocket server standing in for the browser that reads one command and
answers it, and a `Connection` that sends a 6 MiB `Fetch.fulfillRequest`
(as `cdp-pilot`'s `tests/unit/browser/connection.rs`):

```rust
let mut conn = Connection::<CdpEventMessage>::connect(&url).await?;
let id = conn.submit_command(
    "Fetch.fulfillRequest".into(),
    None,
    serde_json::json!({ "requestId": "1", "responseCode": 200, "body": "A".repeat(6 << 20) }),
)?;
// On 3.0.0: Some(Err(Ws(WriteBufferFull(..)))), nothing sent.
let reply = conn.next().await;
```

### Fix

Leave the write buffer unbounded, tungstenite's default:

```diff
--- a/src/conn.rs
+++ b/src/conn.rs
@@ -259,12 +259,13 @@
         retries: u32,
         headers: &ConnectHeaders,
     ) -> Result<Self> {
+        // The write buffer is left unbounded, tungstenite's default: a cap
+        // refuses any one command larger than it (`WriteBufferFull`), which
+        // ends the writer and fails every later command on the
+        // connection, and a command is as large as what it carries (a
+        // `Fetch.fulfillRequest` body, as base64).
         let mut config = WebSocketConfig::default();
 
-        // Cap the internal write buffer so a slow receiver cannot cause
-        // unbounded memory growth (default is usize::MAX).
-        config.max_write_buffer_size = 4 * 1024 * 1024;
-
         if !*WEBSOCKET_DEFAULTS {
             config.max_message_size = None;
             config.max_frame_size = None;
```

What the cap meant to bound stays bounded by the commands themselves: the
writer (`ws_write_loop`) feeds at most 128 commands and flushes them before
it takes more, within its write timeout, and the rest wait in its bounded
channel (`WS_CMD_CHANNEL_CAPACITY`).
