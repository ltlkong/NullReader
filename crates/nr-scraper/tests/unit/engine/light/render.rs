//! The light renderer's tool reached through its first connection, and its tabs given back only
//! once their contexts are gone.

use std::collections::HashMap;

use futures::{SinkExt, StreamExt};
use nr_shared::machine::Machine;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message as WsMessage;

use super::*;
use crate::interfaces::tool::ToolError;

/// A tool that cannot be found: its DevTools address does not resolve.
struct Down {
    many_contexts: bool,
}

#[async_trait]
impl RenderTool for Down {
    fn name(&self) -> &'static str {
        "down"
    }

    async fn endpoint(&self) -> Result<String, ToolError> {
        Err(ToolError::new("failed to lookup address information"))
    }

    fn acts(&self) -> &'static [Verb] {
        &[]
    }

    fn lays_out(&self) -> bool {
        false
    }

    fn many_contexts(&self) -> bool {
        self.many_contexts
    }

    fn refused(&self, what: &str, err: &dyn Display) -> ScrapeError {
        ScrapeError::engine(what.to_string(), err.to_string())
    }
}

#[tokio::test(start_paused = true)]
async fn a_tool_that_cannot_be_connected_to_is_not_there() {
    // A tool whose one connection holds every tab, and one with a connection per tab.
    for many_contexts in [true, false] {
        let sampler = Machine::of(1 << 30, 4).sampler().unwrap();
        let renderer = LightRenderer::new(Down { many_contexts }, &sampler);
        let Err(ScrapeError::Failed(failure)) = renderer.reach().await else {
            panic!("a tool not found is not reached");
        };
        assert_eq!(failure.reason, FailureReason::Unavailable);
        assert!(
            failure.message.starts_with("down connect: "),
            "{}",
            failure.message
        );
    }
}

/// How the tool stood in for answers a make or a disposal of a context.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Answer {
    #[default]
    Now,
    /// Once released ([`Stand::release`]).
    Held,
    /// Refused: a make keeps the context it made, as a tool that holds one context per connection
    /// kept one it failed to set the proxy of; a disposal keeps its context.
    Refused,
}

/// What the tool stood in for is told to do, and what it holds and did.
#[derive(Debug, Default)]
struct Told {
    make: Answer,
    dispose: Answer,
    /// It refuses to open a page.
    no_pages: bool,
    /// The context each connection holds, by the connection's number (from 1).
    contexts: HashMap<usize, String>,
    /// The contexts made so far.
    made: usize,
    /// The pages opened so far.
    pages: usize,
    /// What it did to contexts, in order.
    did: Vec<String>,
}

/// A renderer stood in for on a loopback port, holding one context per connection, as some tools
/// do: another refused while one is there, and gone with its connection. It opens pages as chromey
/// asks, and makes and disposes contexts as told; each command it hears is told to the test, by its
/// method.
struct Stand {
    url: String,
    told: Arc<Mutex<Told>>,
    heard: mpsc::UnboundedReceiver<String>,
    release: watch::Sender<u64>,
}

impl Stand {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/devtools/browser/x", listener.local_addr().unwrap());
        let told = Arc::new(Mutex::new(Told::default()));
        let (hear, heard) = mpsc::unbounded_channel();
        let (release, released) = watch::channel(0);
        let serving = told.clone();
        tokio::spawn(async move {
            let mut number = 0;
            while let Ok((socket, _)) = listener.accept().await {
                number += 1;
                tokio::spawn(serve(
                    number,
                    socket,
                    serving.clone(),
                    hear.clone(),
                    released.clone(),
                ));
            }
        });
        Self {
            url,
            told,
            heard,
            release,
        }
    }

    /// A renderer of one tab on the tool, a connection per tab.
    fn renderer(&self) -> LightRenderer {
        let sampler = Machine::of(1 << 30, 4).sampler().unwrap();
        LightRenderer::new(
            Stood {
                url: self.url.clone(),
            },
            &sampler,
        )
    }

    fn told(&self) -> std::sync::MutexGuard<'_, Told> {
        self.told.lock().unwrap()
    }

    /// Answer what was held, and all from now on, at once.
    fn release(&self) {
        let mut told = self.told();
        told.make = Answer::Now;
        told.dispose = Answer::Now;
        drop(told);
        self.release.send_modify(|released| *released += 1);
    }

    /// Once it heard a command of `method`.
    async fn heard(&mut self, method: &str) {
        while self.heard.recv().await.unwrap() != method {}
    }

    fn did(&self) -> Vec<String> {
        self.told().did.clone()
    }
}

/// One connection to the tool stood in for, its `number`th.
async fn serve(
    number: usize,
    socket: TcpStream,
    told: Arc<Mutex<Told>>,
    hear: mpsc::UnboundedSender<String>,
    mut released: watch::Receiver<u64>,
) {
    let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
    let mut held = Vec::new();
    loop {
        let commands = tokio::select! {
            message = ws.next() => match message {
                Some(Ok(WsMessage::Text(text))) => {
                    let command: Value = serde_json::from_str(&text).unwrap();
                    let method = command["method"].as_str().unwrap_or_default().to_string();
                    let holds = {
                        let told = told.lock().unwrap();
                        (method == "Target.createBrowserContext" && told.make == Answer::Held)
                            || (method == "Target.disposeBrowserContext"
                                && told.dispose == Answer::Held)
                    };
                    let _ = hear.send(method);
                    if holds {
                        held.push(command);
                        continue;
                    }
                    vec![command]
                }
                Some(Ok(_)) => continue,
                Some(Err(_)) | None => break,
            },
            Ok(()) = released.changed(), if !held.is_empty() => std::mem::take(&mut held),
        };
        for command in commands {
            for message in answer(number, &command, &told) {
                if ws
                    .send(WsMessage::Text(message.to_string().into()))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        }
    }
    told.lock().unwrap().contexts.remove(&number);
}

/// What the tool stood in for answers `command` with on its `number`th connection, in order.
fn answer(number: usize, command: &Value, told: &Mutex<Told>) -> Vec<Value> {
    let id = &command["id"];
    let session = command["sessionId"].as_str();
    let mut told = told.lock().unwrap();
    match command["method"].as_str().unwrap_or_default() {
        "Target.createBrowserContext" => {
            if told.contexts.contains_key(&number) {
                told.did
                    .push(format!("{number}: make refused, a context there"));
                return vec![json!({"id": id, "error": {
                    "code": -32000, "message": "Cannot have more than one browser context at a time"
                }})];
            }
            told.made += 1;
            let context = format!("BID-{}", told.made);
            told.contexts.insert(number, context.clone());
            if told.make == Answer::Refused {
                told.did
                    .push(format!("{number}: make failed, {context} kept"));
                return vec![
                    json!({"id": id, "error": {"code": -31998, "message": "InflightConnection"}}),
                ];
            }
            told.did.push(format!("{number}: made {context}"));
            vec![json!({"id": id, "result": {"browserContextId": context}})]
        }
        "Target.disposeBrowserContext" => {
            let context = command["params"]["browserContextId"]
                .as_str()
                .unwrap()
                .to_string();
            if told.dispose == Answer::Refused {
                told.did.push(format!("{number}: {context} not disposed"));
                return vec![json!({"id": id, "error": {"code": -32000, "message": "busy"}})];
            }
            told.contexts.remove(&number);
            told.did.push(format!("{number}: disposed {context}"));
            vec![json!({"id": id, "result": {}})]
        }
        "Target.createTarget" if told.no_pages => {
            vec![json!({"id": id, "error": {"code": -32000, "message": "no page"}})]
        }
        "Target.createTarget" => {
            told.pages += 1;
            let page = format!("page-{}", told.pages);
            vec![
                json!({"method": "Target.targetCreated", "params": {"targetInfo": info(&page, false)}}),
                json!({"id": id, "result": {"targetId": page}}),
            ]
        }
        "Target.attachToTarget" => {
            let page = command["params"]["targetId"].as_str().unwrap();
            let session = format!("{page}-session");
            vec![
                json!({"method": "Target.attachedToTarget", "params": {
                    "sessionId": session,
                    "targetInfo": info(page, true),
                    "waitingForDebugger": false
                }}),
                json!({"id": id, "result": {"sessionId": session}}),
            ]
        }
        "Page.getFrameTree" => {
            let session = session.unwrap();
            let page = session.trim_end_matches("-session");
            let mut out = vec![json!({"id": id, "result": {"frameTree": {"frame": {
                "id": page,
                "loaderId": "loader",
                "url": "about:blank",
                "domainAndRegistry": "",
                "securityOrigin": "://",
                "mimeType": "text/html",
                "secureContextType": "Secure",
                "crossOriginIsolatedContextType": "NotIsolated",
                "gatedAPIFeatures": []
            }}}})];
            // The page loaded, so chromey hands it over.
            for name in ["init", "DOMContentLoaded", "load"] {
                out.push(
                    json!({"method": "Page.lifecycleEvent", "sessionId": session, "params": {
                        "frameId": page, "loaderId": "loader", "name": name, "timestamp": 0.0
                    }}),
                );
            }
            out
        }
        _ => vec![json!({"id": id, "result": {}})],
    }
}

/// A page target's info.
fn info(id: &str, attached: bool) -> Value {
    json!({
        "targetId": id,
        "type": "page",
        "title": "",
        "url": "about:blank",
        "attached": attached,
        "canAccessOpener": false
    })
}

/// The renderer the stand stands in for: a connection per tab, one tab at most.
struct Stood {
    url: String,
}

#[async_trait]
impl RenderTool for Stood {
    fn name(&self) -> &'static str {
        "stood"
    }

    async fn endpoint(&self) -> Result<String, ToolError> {
        Ok(self.url.clone())
    }

    fn most_tabs(&self) -> Option<usize> {
        Some(1)
    }

    fn acts(&self) -> &'static [Verb] {
        &[]
    }

    fn lays_out(&self) -> bool {
        false
    }

    fn many_contexts(&self) -> bool {
        false
    }

    fn refused(&self, what: &str, err: &dyn Display) -> ScrapeError {
        Failure::new(FailureReason::RenderFailed, format!("stood {what}: {err}")).into()
    }
}

/// The paused clock held still while the loopback I/O to the tool stood in for is in flight: a
/// blocking task running keeps it from advancing (`tokio::time::pause`), so no command's bound and
/// no keep-alive ping comes of what the test waits for. Dropped, it lets the clock go.
struct Still {
    _keep: std::sync::mpsc::Sender<()>,
}

fn still() -> Still {
    let (keep, kept) = std::sync::mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || kept.recv());
    Still { _keep: keep }
}

/// A page with nothing to plant, told who it is shown by.
fn request(identity: &BrowserIdentity) -> RenderRequest<'_> {
    RenderRequest {
        proxy: "http://127.0.0.1:9",
        cookies: &[],
        origin: "https://a.example",
        clock: Clock::simulated(0),
        identity,
        notes: EngineNotes::default(),
    }
}

/// The renderer's one tab is out: its place not given back, its connection not free.
fn tab_out(renderer: &LightRenderer) {
    assert_eq!(renderer.tabs.free(), 0, "the tab's place is not given back");
    let connections = renderer.connections.lock().unwrap();
    assert!(
        connections.free.is_empty(),
        "the tab's connection is not free"
    );
}

/// Once the context it held is disposed, the renderer's one tab is given back: the next opens a
/// page in a context of its own on the same connection.
async fn next_tab_once_disposed(stand: &Stand, renderer: &LightRenderer) {
    let identity = crate::interfaces::bundle::sample::built_in();
    stand.release();
    let next = renderer.open(request(&identity)).await.unwrap();
    assert_eq!(
        stand.did(),
        ["1: made BID-1", "1: disposed BID-1", "1: made BID-2"]
    );
    next.close().await;
}

#[tokio::test(start_paused = true)]
async fn a_page_dropped_mid_render_gives_its_tab_back_once_its_context_is_disposed() {
    let _still = still();
    let mut stand = Stand::start().await;
    let renderer = stand.renderer();
    let identity = crate::interfaces::bundle::sample::built_in();
    let page = renderer.open(request(&identity)).await.unwrap();
    stand.told().dispose = Answer::Held;
    // Its step cut short.
    drop(page);
    stand.heard("Target.disposeBrowserContext").await;
    tab_out(&renderer);
    next_tab_once_disposed(&stand, &renderer).await;
}

#[tokio::test(start_paused = true)]
async fn a_page_whose_close_is_cut_short_gives_its_tab_back_once_its_context_is_disposed() {
    let _still = still();
    let mut stand = Stand::start().await;
    let renderer = stand.renderer();
    let identity = crate::interfaces::bundle::sample::built_in();
    let page = renderer.open(request(&identity)).await.unwrap();
    stand.told().dispose = Answer::Held;
    tokio::select! {
        () = page.close() => panic!("its context's disposal is held"),
        () = stand.heard("Target.disposeBrowserContext") => {}
    }
    tab_out(&renderer);
    next_tab_once_disposed(&stand, &renderer).await;
}

#[tokio::test(start_paused = true)]
async fn a_page_dropped_while_its_context_is_made_gives_its_tab_back_once_that_context_is_disposed()
{
    let _still = still();
    let mut stand = Stand::start().await;
    let renderer = stand.renderer();
    let identity = crate::interfaces::bundle::sample::built_in();
    stand.told().make = Answer::Held;
    tokio::select! {
        _ = renderer.open(request(&identity)) => panic!("its context's make is held"),
        () = stand.heard("Target.createBrowserContext") => {}
    }
    tab_out(&renderer);
    // The context made once its step is gone is disposed, and only then is the tab given back.
    next_tab_once_disposed(&stand, &renderer).await;
}

#[tokio::test(start_paused = true)]
async fn a_context_whose_page_was_not_made_gives_its_tab_back_once_it_is_disposed() {
    let _still = still();
    let stand = Stand::start().await;
    let renderer = stand.renderer();
    let identity = crate::interfaces::bundle::sample::built_in();
    {
        let mut told = stand.told();
        told.no_pages = true;
        told.dispose = Answer::Held;
    }
    let Err(ScrapeError::Failed(failure)) = renderer.open(request(&identity)).await.map(drop)
    else {
        panic!("a page the tool did not make fails its step");
    };
    assert_eq!(failure.reason, FailureReason::RenderFailed);
    tab_out(&renderer);
    stand.told().no_pages = false;
    next_tab_once_disposed(&stand, &renderer).await;
}

#[tokio::test(start_paused = true)]
async fn a_tab_whose_context_the_tool_refused_to_dispose_is_retired() {
    let _still = still();
    let stand = Stand::start().await;
    let renderer = stand.renderer();
    let identity = crate::interfaces::bundle::sample::built_in();
    let page = renderer.open(request(&identity)).await.unwrap();
    stand.told().dispose = Answer::Refused;
    page.close().await;
    assert_eq!(stand.did(), ["1: made BID-1", "1: BID-1 not disposed"]);
    tab_out(&renderer);
    assert_eq!(renderer.connections.lock().unwrap().retired.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_make_that_failed_on_a_tabs_own_connection_gives_that_connection_up() {
    let _still = still();
    let stand = Stand::start().await;
    let renderer = stand.renderer();
    let identity = crate::interfaces::bundle::sample::built_in();
    stand.told().make = Answer::Refused;
    let Err(ScrapeError::Failed(failure)) = renderer.open(request(&identity)).await.map(drop)
    else {
        panic!("a context the tool did not make fails its step");
    };
    assert!(
        failure.message.contains("InflightConnection"),
        "{}",
        failure.message
    );
    // The context the failed make left went with its connection: the next tab's is made anew.
    stand.told().make = Answer::Now;
    let next = renderer.open(request(&identity)).await.unwrap();
    assert_eq!(stand.did(), ["1: make failed, BID-1 kept", "2: made BID-2"]);
    next.close().await;
}
