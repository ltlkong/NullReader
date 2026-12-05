use std::sync::Mutex as StdMutex;

use chromey::Command;
use futures::StreamExt;
use serde_json::{Value, json};

use super::*;

fn text(html: &str) -> Piece {
    Piece::Text(html.into())
}

fn slot(place: usize, srcdoc: Option<&str>) -> Piece {
    Piece::Frame(place, srcdoc.map(str::to_string))
}

fn document(pieces: Vec<Piece>, frames: Vec<Option<Read>>) -> Read {
    Read { pieces, frames }
}

fn alone(html: &str) -> Read {
    document(vec![text(html)], Vec::new())
}

#[test]
fn the_pieces_are_read_as_framed_js_gives_them() {
    let pieces: Vec<Piece> = serde_json::from_value(json!([
        "<p>a<iframe",
        [0, null],
        "></iframe><iframe",
        [1, "<b>own</b>"],
        "></iframe>"
    ]))
    .unwrap();
    assert_eq!(
        pieces,
        [
            text("<p>a<iframe"),
            slot(0, None),
            text("></iframe><iframe"),
            slot(1, Some("<b>own</b>")),
            text("></iframe>"),
        ]
    );
}

#[test]
fn a_srcdoc_is_escaped_as_an_attributes_value() {
    assert_eq!(
        srcdoc_of("<p class=\"a\">R&amp;D\u{a0}x</p>"),
        " srcdoc=\"<p class=&quot;a&quot;>R&amp;amp;D&nbsp;x</p>\""
    );
}

#[test]
fn each_frame_read_is_written_as_its_srcdoc_the_frames_it_holds_first() {
    let deep = Some(alone("<b>deep</b>"));
    let frame = document(
        vec![
            text("<p>frame</p><iframe"),
            slot(0, None),
            text("></iframe>"),
        ],
        vec![deep],
    );
    let page = document(
        vec![
            text("<main><iframe"),
            slot(0, None),
            text("></iframe></main>"),
        ],
        vec![Some(frame)],
    );
    assert_eq!(
        compose(&page, usize::MAX),
        "<main><iframe srcdoc=\"<p>frame</p><iframe srcdoc=&quot;<b>deep</b>&quot;></iframe>\"></iframe></main>"
    );
}

#[test]
fn a_frame_not_read_keeps_the_srcdoc_the_page_wrote() {
    let page = document(
        vec![
            text("<iframe"),
            slot(0, Some("<p>own</p>")),
            text("></iframe><iframe"),
            slot(1, None),
            text("></iframe>"),
        ],
        vec![None, None],
    );
    assert_eq!(
        compose(&page, usize::MAX),
        "<iframe srcdoc=\"<p>own</p>\"></iframe><iframe></iframe>"
    );
    // A place no frame was read for is one not read.
    let named = document(
        vec![text("<iframe"), slot(3, None), text("></iframe>")],
        Vec::new(),
    );
    assert_eq!(compose(&named, usize::MAX), "<iframe></iframe>");
}

#[test]
fn the_frames_that_fit_are_written_in_document_order() {
    let page = document(
        vec![
            text("<iframe"),
            slot(1, None),
            text("></iframe><iframe"),
            slot(0, Some("own")),
            text("></iframe>"),
        ],
        vec![Some(alone("<p>second</p>")), Some(alone("<p>first</p>"))],
    );
    let own = "<iframe></iframe><iframe srcdoc=\"own\"></iframe>";
    let first = " srcdoc=\"<p>first</p>\"";
    // Room for the first frame alone: the second keeps the page's srcdoc.
    let most = own.len() + first.len();
    assert_eq!(
        compose(&page, most),
        "<iframe srcdoc=\"<p>first</p>\"></iframe><iframe srcdoc=\"own\"></iframe>"
    );
    // Room for both, the second in place of the page's.
    let both =
        "<iframe srcdoc=\"<p>first</p>\"></iframe><iframe srcdoc=\"<p>second</p>\"></iframe>";
    assert_eq!(compose(&page, both.len()), both);
    // A document larger than the bound has room for no frame.
    assert_eq!(compose(&page, 0), own);
}

#[test]
fn a_frame_holds_what_fits_of_its_own_frames_in_its_room() {
    let frame = document(
        vec![text("<p>f</p><iframe"), slot(0, None), text("></iframe>")],
        vec![Some(alone(&"x".repeat(100)))],
    );
    let page = document(
        vec![text("<iframe"), slot(0, None), text("></iframe>")],
        vec![Some(frame)],
    );
    let shallow = "<iframe srcdoc=\"<p>f</p><iframe></iframe>\"></iframe>";
    assert_eq!(compose(&page, shallow.len() + 10), shallow);
}

#[test]
fn only_a_document_of_the_web_or_one_the_page_made_is_read() {
    let frame = |url: &str| Frame {
        url: url.into(),
        ..Frame::default()
    };
    for url in [
        "https://a.example/",
        "http://a.example/",
        "about:srcdoc",
        "about:blank",
        "blob:https://a.example/1",
        "data:text/html,<p>x</p>",
    ] {
        assert!(readable(&frame(url)), "{url}");
    }
    assert!(!readable(&frame("chrome-error://chromewebdata/")));
    assert!(!readable(&frame("")));
    let failed = Frame {
        unreachable_url: Some("https://a.example/".into()),
        ..frame("https://a.example/")
    };
    assert!(!readable(&failed));
}

#[test]
fn an_element_is_marked_in_the_worlds_own_map_by_its_place() {
    assert_eq!(
        mark("\"k\"", 2),
        "function () { const owners = globalThis[\"k\"] || (globalThis[\"k\"] = new Map()); owners.set(this, 2); }"
    );
    assert_ne!(
        key(),
        key(),
        "each document's reading has a name of its own"
    );
}

/// A session that answers by `answer` (`Ok(None)`: never), and keeps what it was sent.
struct Told {
    answer: fn(&str, &Value) -> Result<Option<Value>>,
    sent: StdMutex<Vec<(String, Value)>>,
}

impl Told {
    fn new(answer: fn(&str, &Value) -> Result<Option<Value>>) -> Self {
        Self {
            answer,
            sent: StdMutex::new(Vec::new()),
        }
    }

    /// What was sent of `method`, its parameters.
    fn sent(&self, method: &str) -> Vec<Value> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _)| m == method)
            .map(|(_, params)| params.clone())
            .collect()
    }
}

#[async_trait]
impl Session for Told {
    async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send,
    {
        let method = cmd.identifier().to_string();
        let params = serde_json::to_value(&cmd).unwrap();
        self.sent
            .lock()
            .unwrap()
            .push((method.clone(), params.clone()));
        match (self.answer)(&method, &params)? {
            Some(answer) => Ok(serde_json::from_value(answer).unwrap()),
            None => std::future::pending().await,
        }
    }

    async fn main_frame(&self) -> Result<FrameId> {
        Ok(FrameId::new("M"))
    }
}

/// A frame as a frame tree tells it.
fn frame(id: &str, url: &str) -> Value {
    json!({
        "id": id, "loaderId": "L", "url": url, "domainAndRegistry": "", "securityOrigin": "",
        "mimeType": "text/html", "secureContextType": "Secure",
        "crossOriginIsolatedContextType": "NotIsolated", "gatedAPIFeatures": []
    })
}

/// Each frame's world, by its id.
fn world_of(frame: &Value) -> i64 {
    match frame.as_str().unwrap() {
        "M" => 1,
        "A" => 2,
        "D" => 3,
        "C" => 4,
        other => panic!("no world for {other}"),
    }
}

/// The element of each frame, in the document that holds it.
fn owner_of(frame: &Value) -> Result<Option<Value>> {
    let node = match frame.as_str().unwrap() {
        "A" => 10,
        "C" => 11,
        "D" => 12,
        other => {
            return Err(Error::Refused {
                code: -32000,
                message: format!("Frame with the given id was not found: {other}"),
            });
        }
    };
    Ok(Some(json!({ "backendNodeId": node })))
}

/// What a document's world answers to the page's elements and scripts.
fn elements(method: &str, params: &Value) -> Result<Option<Value>> {
    Ok(Some(match method {
        "Page.createIsolatedWorld" => json!({ "executionContextId": world_of(&params["frameId"]) }),
        "DOM.getFrameOwner" => return owner_of(&params["frameId"]),
        "DOM.resolveNode" => json!({ "object": {
            "type": "object",
            "objectId": format!("{}@{}", params["backendNodeId"], params["executionContextId"]),
        }}),
        "Runtime.callFunctionOn" => json!({ "result": { "type": "undefined" } }),
        "Runtime.releaseObjectGroup" => json!({}),
        "Runtime.evaluate" => {
            let pieces = match params["contextId"].as_i64().unwrap() {
                1 => json!([
                    "<main><iframe",
                    [0, null],
                    "></iframe><iframe",
                    [1, "<p>own</p>"],
                    "></iframe></main>"
                ]),
                2 => json!(["<p>A</p><iframe", [0, "<b>x</b>"], "></iframe>"]),
                3 => json!(["<b>\"deep\"</b>"]),
                4 => json!(["<p>C</p>"]),
                other => panic!("no document in world {other}"),
            };
            json!({ "result": { "type": "object", "value": pieces } })
        }
        other => panic!("sent {other}"),
    }))
}

/// The page: its frame tree, then its documents' worlds.
fn page(method: &str, params: &Value) -> Result<Option<Value>> {
    if method == "Page.getFrameTree" {
        return Ok(Some(json!({ "frameTree": {
            "frame": frame("M", "https://a.example/"),
            "childFrames": [
                {
                    "frame": frame("A", "https://a.example/a"),
                    "childFrames": [{ "frame": frame("D", "about:srcdoc") }]
                },
                // On the browser's own error page: not read.
                { "frame": frame("E", "chrome-error://chromewebdata/") }
            ]
        }})));
    }
    elements(method, params)
}

/// The cross-site frame `C`, over its own session.
fn cross_site_frame(method: &str, params: &Value) -> Result<Option<Value>> {
    if method == "Page.getFrameTree" {
        return Ok(Some(
            json!({ "frameTree": { "frame": frame("C", "https://b.example/widget") } }),
        ));
    }
    elements(method, params)
}

/// The page's cross-site frames: `C`, held by the page's own document.
#[derive(Default)]
struct Sites {
    held: HashMap<FrameId, Vec<FrameId>>,
    attached: StdMutex<Vec<String>>,
    detached: StdMutex<Vec<Vec<(String, Value)>>>,
}

impl Sites {
    fn holding_c() -> Self {
        Self {
            held: HashMap::from([(FrameId::new("M"), vec![FrameId::new("C")])]),
            ..Self::default()
        }
    }
}

#[async_trait]
impl CrossSite for Sites {
    type Session = Told;

    async fn held(&self) -> Result<HashMap<FrameId, Vec<FrameId>>> {
        Ok(self.held.clone())
    }

    async fn attach(&self, frame: &FrameId) -> Result<Told> {
        self.attached.lock().unwrap().push(frame.inner().clone());
        Ok(Told::new(cross_site_frame))
    }

    async fn detach(&self, session: Told) {
        self.detached
            .lock()
            .unwrap()
            .push(session.sent.into_inner().unwrap());
    }
}

fn world() -> World {
    World::new("w".into(), futures::stream::pending().boxed())
}

fn far() -> Instant {
    Instant::now() + std::time::Duration::from_secs(60)
}

#[tokio::test(start_paused = true)]
async fn each_frame_is_read_in_its_own_world_and_written_into_its_iframe() {
    let page = Told::new(page);
    let sites = Sites::holding_c();
    let html = with_frames(&world(), &page, &sites, usize::MAX, far())
        .await
        .unwrap()
        .unwrap();
    let d = "<b>\"deep\"</b>";
    let a = format!("<p>A</p><iframe{}></iframe>", srcdoc_of(d));
    let c = "<p>C</p>";
    assert_eq!(
        html,
        format!(
            "<main><iframe{}></iframe><iframe{}></iframe></main>",
            srcdoc_of(&a),
            srcdoc_of(c)
        )
    );
    // Each frame's element marked by its place in the world of the document that holds it.
    let marked: Vec<(Value, String)> = page
        .sent("DOM.resolveNode")
        .into_iter()
        .map(|p| {
            (
                p["backendNodeId"].clone(),
                p["objectGroup"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        marked
            .iter()
            .map(|(node, _)| node.clone())
            .collect::<Vec<_>>(),
        [json!(10), json!(11), json!(12)]
    );
    assert_eq!(page.sent("DOM.resolveNode")[0]["executionContextId"], 1);
    assert_eq!(page.sent("DOM.resolveNode")[2]["executionContextId"], 2);
    let calls = page.sent("Runtime.callFunctionOn");
    assert!(
        calls[0]["functionDeclaration"]
            .as_str()
            .unwrap()
            .contains("owners.set(this, 0)")
    );
    assert!(
        calls[1]["functionDeclaration"]
            .as_str()
            .unwrap()
            .contains("owners.set(this, 1)")
    );
    assert_eq!(calls[0]["objectId"], "10@1");
    // Every document's elements let go of, each by its own name.
    let released: Vec<Value> = page
        .sent("Runtime.releaseObjectGroup")
        .into_iter()
        .map(|p| p["objectGroup"].clone())
        .collect();
    assert_eq!(released.len(), 3, "the page's, A's and D's");
    assert_eq!(released[0], json!(marked[0].1), "the page's own name");
    assert_ne!(released[0], released[1]);
    // The cross-site frame read over its own session, then let go of.
    assert_eq!(*sites.attached.lock().unwrap(), ["C"]);
    let detached = sites.detached.lock().unwrap();
    assert_eq!(detached.len(), 1);
    assert!(
        detached[0]
            .iter()
            .any(|(m, p)| m == "Page.createIsolatedWorld" && p["frameId"] == "C")
    );
    // Each frame's document read as a frame's, the page's as its own.
    let read_as: Vec<(i64, bool)> = page
        .sent("Runtime.evaluate")
        .iter()
        .map(|p| {
            let expression = p["expression"].as_str().unwrap();
            (
                p["contextId"].as_i64().unwrap(),
                expression.ends_with(", true)"),
            )
        })
        .collect();
    assert_eq!(read_as, [(1, false), (2, true), (3, true)]);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_holds_no_frame_is_its_own_document() {
    let page = Told::new(|method, _| {
        assert_eq!(method, "Page.getFrameTree");
        Ok(Some(
            json!({ "frameTree": { "frame": frame("M", "https://a.example/") } }),
        ))
    });
    let read = with_frames(&world(), &page, &Sites::default(), usize::MAX, far()).await;
    assert_eq!(read, Ok(None));
    // A cross-site frame alone is a frame the page holds.
    let page = Told::new(|method, params| {
        if method == "Page.getFrameTree" {
            return Ok(Some(
                json!({ "frameTree": { "frame": frame("M", "https://a.example/") } }),
            ));
        }
        elements(method, params)
    });
    let read = with_frames(&world(), &page, &Sites::holding_c(), usize::MAX, far()).await;
    assert!(read.unwrap().unwrap().contains(&srcdoc_of("<p>C</p>")));
}

#[tokio::test(start_paused = true)]
async fn a_frame_that_cannot_be_read_keeps_the_pages_srcdoc_and_the_page_is_read() {
    // `D`'s document throws as it is read; `C` is gone before it is reached.
    fn throwing(method: &str, params: &Value) -> Result<Option<Value>> {
        if method == "Runtime.evaluate" && params["contextId"] == 3 {
            return Err(Error::Script("TypeError: no".into()));
        }
        page(method, params)
    }
    struct Gone;
    #[async_trait]
    impl CrossSite for Gone {
        type Session = Told;
        async fn held(&self) -> Result<HashMap<FrameId, Vec<FrameId>>> {
            Ok(HashMap::from([(
                FrameId::new("M"),
                vec![FrameId::new("C")],
            )]))
        }
        async fn attach(&self, _: &FrameId) -> Result<Told> {
            Err(Error::Gone("No target with given id found".into()))
        }
        async fn detach(&self, _: Told) {
            panic!("nothing was attached");
        }
    }
    let page = Told::new(throwing);
    let html = with_frames(&world(), &page, &Gone, usize::MAX, far())
        .await
        .unwrap()
        .unwrap();
    let a = format!("<p>A</p><iframe{}></iframe>", srcdoc_of("<b>x</b>"));
    assert_eq!(
        html,
        format!(
            "<main><iframe{}></iframe><iframe{}></iframe></main>",
            srcdoc_of(&a),
            srcdoc_of("<p>own</p>")
        )
    );
}

#[tokio::test(start_paused = true)]
async fn a_frame_that_does_not_answer_in_time_is_not_read() {
    // `A`'s document never answers its read.
    fn hung(method: &str, params: &Value) -> Result<Option<Value>> {
        if method == "Runtime.evaluate" && params["contextId"] == 2 {
            return Ok(None);
        }
        page(method, params)
    }
    let page = Told::new(hung);
    let until = Instant::now() + std::time::Duration::from_secs(5);
    let started = Instant::now();
    let html = with_frames(&world(), &page, &Sites::holding_c(), usize::MAX, until)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(started.elapsed(), std::time::Duration::from_secs(5));
    assert_eq!(
        html,
        format!(
            "<main><iframe></iframe><iframe{}></iframe></main>",
            srcdoc_of("<p>C</p>")
        )
    );
}

#[tokio::test(start_paused = true)]
async fn the_pages_own_document_failing_its_read_fails_it() {
    fn moved(method: &str, params: &Value) -> Result<Option<Value>> {
        if method == "Runtime.evaluate" && params["contextId"] == 1 {
            return Err(Error::Moved("Cannot find context with specified id".into()));
        }
        page(method, params)
    }
    let page = Told::new(moved);
    let read = with_frames(&world(), &page, &Sites::holding_c(), usize::MAX, far()).await;
    assert!(matches!(read, Err(Error::Moved(_))), "{read:?}");
}
