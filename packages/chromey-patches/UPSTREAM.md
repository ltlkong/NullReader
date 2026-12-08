# chromey: reports and fixes prepared for spider-rs/chromey (not submitted)

This folder carries chromey 3.0.0 with five fixes and one addition (`chromey/` is the
crates.io release with `0001-handler-run-sends-page-navigate-once.patch`,
`0002-connection-writes-a-command-however-large.patch`,
`0003-handler-enables-network-on-a-worker-before-it-runs.patch`,
`0004-browser-tells-its-websocket-local-address.patch`,
`0005-handler-leaves-a-page-s-cross-site-frames-to-its-caller.patch` and
`0006-connection-reads-a-lone-surrogate-escape-as-chrome-writes-it.patch` applied; its manifest
lists no examples, tests or benches, which are not copied). Every workspace
that builds chromey uses it through `[patch.crates-io]` in its `Cargo.toml`
(the repository's, `../../Cargo.toml`, and each workspace built on its
crates).

To drop it: once a chromey release fixes all five and has the addition, remove the `chromey` line of
`[patch.crates-io]` from each of those workspaces and this folder, and move
`chromey` in `[workspace.dependencies]` of `../../Cargo.toml` to that
release. A release fixes them when:

- it sends one `Page.navigate` per navigation from `Handler::run` (its
  `TargetEvent::Command` branch no longer submits the navigation itself;
  the first issue's test passes);
- its `Connection::connect_with_retries_and_headers` (`src/conn.rs`) no
  longer caps `max_write_buffer_size` below the largest command a page
  sends, or caps it not at all (`cdp-pilot`'s
  `tests/unit/browser/connection.rs` passes on it);
- it enables the `Network` domain on a dedicated worker it auto-attaches
  before it sends `Runtime.runIfWaitingForDebugger` to it (its
  `TargetAttachedToTarget` branch in `src/handler/target.rs`);
- it does not run a cross-site frame it auto-attached waiting for the
  debugger before the page's caller can set what the frame must have
  (here: `Page::take_cross_site_frames` hands a page's frames over and
  leaves them waiting, `Page::execute_on` sends a command on a frame's
  session, and the caller runs each; `cdp-pilot`'s
  `tests/unit/page/frames.rs` checks the order on the wire);
- its connection reads a message whose strings hold a lone UTF-16
  surrogate's escape, as Chrome writes one, instead of dropping it, and
  says where a caller sees it when it drops one it still cannot read
  (`decode_message` in `src/conn.rs`; `cdp-pilot`'s
  `tests/unit/browser/connection.rs` passes on it). `cdp-pilot`'s frame
  sessions read the messages Chrome carries inside another's string through
  the same reading (`chromey::conn::replace_lone_surrogates`): a release
  without that function needs `src/page/frame_session.rs` to read them so
  another way first;
- its `Browser` tells the local address of its websocket (the addition:
  `Browser::local_addr`, read from `Connection::local_addr` before the
  connection goes into the `Handler`, which keeps it out of reach). A
  scraper whose browser it found by a debugger address on another network
  learns from it the interface the browser reaches it on.

To rebuild `chromey/` from a release: copy the crate from the cargo registry
(`src/`, `build.rs`, `Cargo.toml`, `README.md`, the two licences), remove its
`[[example]]`, `[[test]]` and `[[bench]]` sections from `Cargo.toml`, and
inside it `patch -p1 < 0001-handler-run-sends-page-navigate-once.patch`,
then `patch -p1 < 0002-connection-writes-a-command-however-large.patch`,
then `patch -p1 < 0003-handler-enables-network-on-a-worker-before-it-runs.patch`,
then `patch -p1 < 0004-browser-tells-its-websocket-local-address.patch`,
then `patch -p1 < 0005-handler-leaves-a-page-s-cross-site-frames-to-its-caller.patch`,
then `patch -p1 < 0006-connection-reads-a-lone-surrogate-escape-as-chrome-writes-it.patch`.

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

---

## Issue: a dedicated worker's script never ends in the page's network events

### Summary

Chrome loads a dedicated worker's script in the browser process for the
worker. The page's session tells the request sent
(`Network.requestWillBeSent`, type `Script`), but its reply and its end
(`Network.responseReceived`, `Network.loadingFinished`) are told on the
worker's own session alone, and only when that session's `Network` domain
was enabled before the worker ran. The handler auto-attaches every child
target waiting for the debugger and sends `Runtime.runIfWaitingForDebugger`
at once, with no domain enabled: the end is never told anywhere, and a
caller following the page's requests sees the worker's script on its way
for ever. A second session attached to the worker later and enabling
`Network` there does not hear it either: the script came before.

### Reproduce

Any page that starts a dedicated worker, with the page's `Network` domain
enabled: `requestWillBeSent` for the worker's script on the page's session,
`responseReceivedExtraInfo` there too, then `Target.attachedToTarget`
(`type: "worker"`, `waitingForDebugger: true`), and no
`responseReceived`, `loadingFinished` or `loadingFailed` for it on any
session. Enabling `Network` on the worker's session before
`Runtime.runIfWaitingForDebugger` tells both there, under the page's
request id.

### Fix

Enable `Network` on a dedicated worker's session before it is told to run.
Its events come under a session the handler does not know, so they go to
the browser's listeners (a caller hears them there, by the request ids the
page told sent):

```diff
--- a/src/handler/target.rs
+++ b/src/handler/target.rs
@@ -29,6 +29,7 @@
 use chromey_cdp::cdp::browser_protocol::{
     browser::BrowserContextId,
     log as cdplog,
+    network::EnableParams,
     page::{FrameId, GetFrameTreeParams},
     target::{AttachToTargetParams, SessionId, SetAutoAttachParams, TargetId, TargetInfo},
 };
@@ -487,6 +488,20 @@
             }
             // `Target` events
             CdpEvent::TargetAttachedToTarget(ev) => {
+                // Chrome loads a dedicated worker's script for it and tells
+                // the script's reply and end on the worker's own session
+                // alone (its sending, on the page's): its `Network` domain
+                // is enabled while the worker still waits, or they are
+                // never told. They come as events of a session this handler
+                // does not know, which go to the browser's listeners.
+                if ev.waiting_for_debugger && ev.target_info.r#type == "worker" {
+                    let enable_network = EnableParams::default();
+                    self.queued_events.push_back(TargetEvent::Request(Request {
+                        method: enable_network.identifier(),
+                        session_id: Some(ev.session_id.clone().into()),
+                        params: serde_json::to_value(enable_network).unwrap_or_default(),
+                    }));
+                }
                 if ev.waiting_for_debugger {
                     let runtime_cmd = ATTACH_TARGET.clone();
 
```

---

## Issue: an auto-attached cross-site frame runs before its caller can set anything on it

### Summary

A page's session auto-attaches its child targets waiting for the debugger
(`Target.setAutoAttach` with `waitForDebuggerOnStart: true`), and the
handler sends `Runtime.runIfWaitingForDebugger` to each child as soon as it
is told attached. A cross-site frame (an `iframe` target, in a process of
its own) takes none of the page's emulation: `Emulation.setTimezoneOverride`
on the page's session leaves the frame on the browser's own time zone until
the frame's own session sets it. The caller hears the frame's
`Target.attachedToTarget` only after the handler queued its run, so what it
sends the frame comes after the frame's first scripts: a page set to
`America/Chicago` has a cross-site frame that reads UTC (measured on a
Chromium 158 build). Nothing lets a caller set what a child target must
have before it runs, which is what waiting for the debugger is for.

### Reproduce

A page with its time zone overridden loads a cross-site iframe whose script
reads `Intl.DateTimeFormat().resolvedOptions().timeZone` at once, and a
caller listening for the page's `Target.attachedToTarget` sends
`Emulation.setTimezoneOverride` on the frame's session. On the wire the
frame's session gets `Runtime.runIfWaitingForDebugger` from the handler
before the override, and the frame's script reports the browser's own zone.
`cdp-pilot`'s `tests/unit/page/frames.rs` stands in for the browser and
checks the order on the wire.

### Cause

`Target::on_event`, `src/handler/target.rs`, the `TargetAttachedToTarget`
branch queues `Runtime.runIfWaitingForDebugger` on the child's session for
every child that waits, before the event reaches any listener.

### Fix

A page's caller may take its cross-site frames over:
`Page::take_cross_site_frames()` returns a receiver of their
`Target.attachedToTarget` events, and while it lives the handler leaves each
frame waiting. The caller sends what the frame must have on its session
(`Page::execute_on(session, cmd)`) and runs it there. Once the receiver is
closed or dropped, the handler runs the frames that attach after it itself.
Workers and every other child are run as before:

```diff
--- a/src/handler/target.rs
+++ b/src/handler/target.rs
@@ -502,7 +509,14 @@
                         params: serde_json::to_value(enable_network).unwrap_or_default(),
                     }));
                 }
-                if ev.waiting_for_debugger {
+                // A cross-site frame is handed to the page's caller when it
+                // runs them: it waits until the caller sent it what it must
+                // have before its first script (a page's emulation, such as
+                // its time zone, is not a frame's of another process) and
+                // runs it. Every other target is run here at once.
+                let handed_over =
+                    ev.target_info.r#type == "iframe" && self.hand_over_cross_site_frame(ev);
+                if ev.waiting_for_debugger && !handed_over {
                     let runtime_cmd = ATTACH_TARGET.clone();
```

The rest of the patch is the hand-over's plumbing: the receiver's sender
kept on the `Target` (a new `TargetMessage::CrossSiteFrames`, taken on both
handler paths), `hand_over_cross_site_frame`, which drops a sender whose
receiver went, and `Page::execute_on`. The parallel handler
(`handler/parallel/`) is not covered.

---

## Issue: a message holding a lone UTF-16 surrogate is dropped, and a paused request with it

### Summary

Chrome writes a string in its JSON as it holds it, lone UTF-16 surrogates
too, as an escape such as `\udbae` with no trailing surrogate after it. It
does so for a request's binary body in `Fetch.requestPaused`'s
`request.postData`, and for any page string cut inside a pair (a script's
value read by `Runtime.callFunctionOn`). `serde_json` refuses such a string
(`lone leading surrogate in hex escape`), so the whole message fails to
decode, and `decode_message` (`src/conn.rs`) skips it at `debug`. A
`Fetch.requestPaused` so skipped never reaches the caller, which never
answers it: the request stays paused for good. A response so skipped leaves
its command waiting until its timeout.

### Reproduce

With `Fetch.enable` on a page whose main frame posts a binary body by XHR
(Kasada's `POST …/tl` on www.realtor.com, measured on Chrome 158): the
request's `Network.requestWillBeSent` is heard, its `Fetch.requestPaused`
is not, and the request gets no response, failure or end. The raw event
(about 48 KB) holds `\udbae`-style escapes in `request.postData`. A test
with a WebSocket server standing in for the browser, sending such an event,
is `cdp-pilot`'s `tests/unit/browser/connection.rs`
(`a_paused_request_whose_body_holds_lone_surrogates_is_read`).

### Fix

Read the message as Chrome writes it: before parsing, each `\u` escape of a
lone surrogate (one not in a pair) is written as `\ufffd`, U+FFFD, as a
lossy UTF-16 reading does. The escape keeps its length, so a message is
copied only when it holds one; one that holds none is parsed as it came. A
message that still cannot be read is logged at `warn` with its method or
id, not skipped silently: a dropped pause or answer is a hang to its
caller.

```rust
pub fn replace_lone_surrogates(json: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let mut read = std::borrow::Cow::Borrowed(json);
    let mut at = 0;
    while let Some(found) = json.get(at..).and_then(|rest| memchr::memchr(b'\\', rest)) {
        let escape = at + found;
        at = match utf16_unit(json, escape) {
            Some(0xD800..=0xDBFF)
                if matches!(utf16_unit(json, escape + 6), Some(0xDC00..=0xDFFF)) =>
            {
                escape + 12
            }
            Some(0xD800..=0xDFFF) => {
                read.to_mut()[escape + 2..escape + 6].copy_from_slice(b"fffd");
                escape + 6
            }
            Some(_) => escape + 6,
            None => escape + 2,
        };
    }
    read
}
```

`decode_message` parses what it returns, in both of its forms (with and
without `serde_stacker`), and its log no longer slices a preview of the
text at byte 512, which panics when that byte is inside a character. The
function is public: a caller reading the messages Chrome carries inside
another's string (`Target.receivedMessageFromTarget`) reads them the same
way.
