use std::sync::Mutex as StdMutex;

use async_trait::async_trait;
use chromey::Command;
use chromey::cdp::browser_protocol::page::FrameId;
use futures::channel::mpsc;

use super::*;

/// A page that answers the world's commands and counts them.
#[derive(Default)]
struct Counted {
    sent: StdMutex<Vec<String>>,
    live: StdMutex<i64>,
    /// The page goes on to another document as each world is made.
    moving: bool,
}

impl Counted {
    fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }

    /// A new document: its world has another id.
    fn navigate(&self) {
        *self.live.lock().unwrap() += 1;
    }
}

#[async_trait]
impl Session for Counted {
    async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send,
    {
        let method = cmd.identifier().to_string();
        let params = serde_json::to_value(&cmd).unwrap();
        self.sent.lock().unwrap().push(method.clone());
        let live = *self.live.lock().unwrap();
        let answer = match method.as_str() {
            "Page.createIsolatedWorld" => {
                assert_eq!(params["worldName"], "w");
                if self.moving {
                    self.navigate();
                }
                serde_json::json!({ "executionContextId": live })
            }
            "Runtime.evaluate" => {
                if params["contextId"] != live {
                    return Err(Error::from(chromey::error::CdpError::Chrome(
                        chromey::types::Error {
                            code: -32000,
                            message: STALE_CONTEXT.into(),
                        },
                    )));
                }
                serde_json::json!({ "result": { "type": "number", "value": live } })
            }
            other => panic!("the world sent {other}"),
        };
        Ok(serde_json::from_value(answer).unwrap())
    }

    async fn main_frame(&self) -> Result<FrameId> {
        Ok(FrameId::new("MAIN"))
    }
}

fn world() -> (World, mpsc::UnboundedSender<()>) {
    let (commit, commits) = mpsc::unbounded();
    (World::new("w".into(), commits.boxed()), commit)
}

const CREATE: &str = "Page.createIsolatedWorld";
const EVALUATE: &str = "Runtime.evaluate";

#[tokio::test]
async fn scripts_on_one_document_make_its_world_once() {
    let (world, _commit) = world();
    let page = Counted::default();
    for _ in 0..5 {
        assert_eq!(world.run::<_, i64>(&page, "1").await.unwrap(), 0);
    }
    // Five scripts, six round trips; made anew per script, ten.
    assert_eq!(
        page.sent(),
        [CREATE, EVALUATE, EVALUATE, EVALUATE, EVALUATE, EVALUATE]
    );
}

#[tokio::test]
async fn a_new_document_gets_a_new_world() {
    let (world, commit) = world();
    let page = Counted::default();
    world.run::<_, i64>(&page, "1").await.unwrap();
    page.navigate();
    commit.unbounded_send(()).unwrap();
    assert_eq!(world.run::<_, i64>(&page, "1").await.unwrap(), 1);
    assert_eq!(world.run::<_, i64>(&page, "1").await.unwrap(), 1);
    assert_eq!(page.sent(), [CREATE, EVALUATE, CREATE, EVALUATE, EVALUATE]);
}

#[tokio::test]
async fn a_world_that_died_before_its_commit_was_read_is_made_again() {
    let (world, _commit) = world();
    let page = Counted::default();
    world.run::<_, i64>(&page, "1").await.unwrap();
    // The document changed; its commit is not read yet.
    page.navigate();
    assert_eq!(world.run::<_, i64>(&page, "1").await.unwrap(), 1);
    assert_eq!(page.sent(), [CREATE, EVALUATE, EVALUATE, CREATE, EVALUATE]);
}

#[tokio::test]
async fn a_script_refused_again_on_the_world_made_anew_is_moved() {
    let (world, _commit) = world();
    let page = Counted {
        moving: true,
        ..Counted::default()
    };
    let moved = world.run::<_, i64>(&page, "1").await;
    assert!(matches!(moved, Err(Error::Moved(_))), "{moved:?}");
    // Sent twice, never a third time.
    assert_eq!(page.sent(), [CREATE, EVALUATE, CREATE, EVALUATE]);
}

#[tokio::test]
async fn the_documents_are_counted_by_the_commits_told() {
    let (world, commit) = world();
    let page = Counted::default();
    assert_eq!(world.documents().await, 0);
    world.run::<_, i64>(&page, "1").await.unwrap();
    page.navigate();
    commit.unbounded_send(()).unwrap();
    commit.unbounded_send(()).unwrap();
    assert_eq!(world.documents().await, 2);
    // The world kept was dropped as the count read the commits.
    assert_eq!(world.run::<_, i64>(&page, "1").await.unwrap(), 1);
    assert_eq!(world.documents().await, 2);
    assert_eq!(page.sent(), [CREATE, EVALUATE, CREATE, EVALUATE]);
}

#[tokio::test]
async fn a_script_that_throws_is_an_error_and_keeps_the_world() {
    struct Throws(Counted);
    #[async_trait]
    impl Session for Throws {
        async fn call<C>(&self, cmd: C) -> Result<C::Response>
        where
            C: Command + Send + 'static,
            C::Response: Send,
        {
            if cmd.identifier() == EVALUATE {
                self.0.sent.lock().unwrap().push(EVALUATE.into());
                let thrown = serde_json::json!({
                    "result": { "type": "object" },
                    "exceptionDetails": {
                        "exceptionId": 1, "text": "Uncaught", "lineNumber": 0, "columnNumber": 0,
                        "exception": { "type": "object", "description": "SyntaxError: bad selector" }
                    }
                });
                return Ok(serde_json::from_value(thrown).unwrap());
            }
            self.0.call(cmd).await
        }
        async fn main_frame(&self) -> Result<FrameId> {
            self.0.main_frame().await
        }
    }
    let (world, _commit) = world();
    let page = Throws(Counted::default());
    for _ in 0..2 {
        assert_eq!(
            world.run::<_, i64>(&page, "x").await,
            Err(Error::Script("SyntaxError: bad selector".into()))
        );
    }
    assert_eq!(page.0.sent(), [CREATE, EVALUATE, EVALUATE]);
}

#[test]
fn undefined_is_null_and_a_value_json_does_not_hold_is_the_error() {
    let object =
        |json: serde_json::Value| -> RemoteObject { serde_json::from_value(json).unwrap() };
    assert_eq!(
        value_of(object(serde_json::json!({ "type": "undefined" }))),
        Ok(serde_json::Value::Null)
    );
    assert_eq!(
        value_of(object(serde_json::json!({ "type": "number", "value": 2 }))),
        Ok(serde_json::json!(2))
    );
    assert!(matches!(
        value_of(object(
            serde_json::json!({ "type": "number", "unserializableValue": "NaN" })
        )),
        Err(Error::Other(_))
    ));
    assert!(matches!(
        value_of(object(
            serde_json::json!({ "type": "object", "objectId": "1.2.3" })
        )),
        Err(Error::Other(_))
    ));
}

#[test]
fn init_scripts_go_into_the_world() {
    let (world, _commit) = world();
    let params = world.init_script("x = 1").unwrap();
    assert_eq!(params.world_name.as_deref(), Some("w"));
}

#[tokio::test]
async fn a_frames_world_is_made_in_the_frame_for_each_read_and_kept_by_no_one() {
    let (world, _commit) = world();
    let page = Counted::default();
    for _ in 0..2 {
        world.frame(&page, FrameId::new("F")).await.unwrap();
    }
    // The page's own world is still to make.
    world.run::<_, i64>(&page, "1").await.unwrap();
    assert_eq!(page.sent(), [CREATE, CREATE, CREATE, EVALUATE]);
}

#[tokio::test]
async fn a_script_in_a_world_whose_document_went_away_is_moved_at_once() {
    let page = Counted::default();
    let stale = ExecutionContextId::new(5);
    let moved = run_in::<_, i64>(&page, stale, "1").await;
    assert!(matches!(moved, Err(Error::Moved(_))), "{moved:?}");
    // Never made again.
    assert_eq!(page.sent(), [EVALUATE]);
}

/// A document whose element `3` is resolved into the world `7` as the object `o`, and whose
/// function calls throw when `throws`.
#[derive(Default)]
struct Elements {
    sent: StdMutex<Vec<(String, serde_json::Value)>>,
    throws: bool,
}

#[async_trait]
impl Session for Elements {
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
        let answer = match method.as_str() {
            "DOM.resolveNode" => {
                if params["backendNodeId"] != 3 {
                    return Err(Error::Gone("No node with given id found".into()));
                }
                serde_json::json!({ "object": { "type": "object", "subtype": "node", "objectId": "o" } })
            }
            "Runtime.callFunctionOn" if self.throws => serde_json::json!({
                "result": { "type": "object" },
                "exceptionDetails": {
                    "exceptionId": 1, "text": "Uncaught", "lineNumber": 0, "columnNumber": 0,
                    "exception": { "type": "object", "description": "TypeError: no" }
                }
            }),
            "Runtime.callFunctionOn" => serde_json::json!({ "result": { "type": "undefined" } }),
            "Runtime.releaseObjectGroup" => serde_json::json!({}),
            other => panic!("sent {other}"),
        };
        Ok(serde_json::from_value(answer).unwrap())
    }

    async fn main_frame(&self) -> Result<FrameId> {
        Ok(FrameId::new("MAIN"))
    }
}

#[tokio::test]
async fn a_function_is_called_on_the_element_resolved_into_the_world_alone() {
    let page = Elements::default();
    let world = ExecutionContextId::new(7);
    call_on(&page, world, BackendNodeId::new(3), "g", "function () {}")
        .await
        .unwrap();
    release(&page, "g").await.unwrap();
    let sent = page.sent.lock().unwrap().clone();
    let methods: Vec<&str> = sent.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(
        methods,
        [
            "DOM.resolveNode",
            "Runtime.callFunctionOn",
            "Runtime.releaseObjectGroup"
        ]
    );
    assert_eq!(
        sent[0].1,
        serde_json::json!({ "backendNodeId": 3, "executionContextId": 7, "objectGroup": "g" })
    );
    // On the object, never in a context of its own (the main world's).
    assert_eq!(sent[1].1["objectId"], "o");
    assert_eq!(sent[1].1["functionDeclaration"], "function () {}");
    assert!(sent[1].1.get("executionContextId").is_none());
    assert_eq!(sent[2].1, serde_json::json!({ "objectGroup": "g" }));
}

#[tokio::test]
async fn an_element_gone_or_a_function_that_throws_is_the_error() {
    let page = Elements::default();
    let world = ExecutionContextId::new(7);
    let gone = call_on(&page, world, BackendNodeId::new(4), "g", "function () {}").await;
    assert!(matches!(gone, Err(Error::Gone(_))), "{gone:?}");
    let throws = Elements {
        throws: true,
        ..Elements::default()
    };
    assert_eq!(
        call_on(&throws, world, BackendNodeId::new(3), "g", "function () {}").await,
        Err(Error::Script("TypeError: no".into()))
    );
}
