use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as WsMessage;

use super::*;
use crate::Settings;

const ZONE: &str = "Emulation.setTimezoneOverride";
const RUN: &str = "Runtime.runIfWaitingForDebugger";

fn chicago() -> TargetCommand {
    TargetCommand::set_timezone("America/Chicago").unwrap()
}

/// `frame` attached on its session `<frame>-session`, waiting for the debugger or already running.
fn attached(frame: &str, waiting: bool) -> EventAttachedToTarget {
    serde_json::from_value(json!({
        "sessionId": format!("{frame}-session"),
        "targetInfo": info(frame, "iframe", true),
        "waitingForDebugger": waiting
    }))
    .unwrap()
}

fn info(id: &str, kind: &str, attached: bool) -> Value {
    json!({
        "targetId": id,
        "type": kind,
        "title": "",
        "url": "about:blank",
        "attached": attached,
        "canAccessOpener": false
    })
}

/// Frames' sessions stood in for: each command sent is told, as (session, method, params); the
/// method `refuses` names fails, and `exist` says whether a frame still exists.
struct Sessions {
    sent: mpsc::UnboundedSender<(String, String, Value)>,
    refuses: Option<&'static str>,
    exist: bool,
}

impl Sessions {
    fn new(
        refuses: Option<&'static str>,
        exist: bool,
    ) -> (Self, mpsc::UnboundedReceiver<(String, String, Value)>) {
        let (sent, told) = mpsc::unbounded_channel();
        (
            Self {
                sent,
                refuses,
                exist,
            },
            told,
        )
    }
}

#[async_trait]
impl FrameStart for Sessions {
    async fn send(&self, session: &SessionId, command: &TargetCommand) -> Result<()> {
        let _ = self.sent.send((
            session.inner().clone(),
            command.method.clone(),
            command.params.clone(),
        ));
        if self.refuses == Some(command.method.as_str()) {
            return Err(Error::Refused {
                code: -32000,
                message: "Timezone override is already in effect".into(),
            });
        }
        Ok(())
    }

    async fn exists(&self, _: &TargetId) -> Result<bool> {
        Ok(self.exist)
    }
}

/// What was told so far: each method, with the session it went on.
fn told_so_far(
    told: &mut mpsc::UnboundedReceiver<(String, String, Value)>,
) -> Vec<(String, String)> {
    std::iter::from_fn(|| told.try_recv().ok())
        .map(|(session, method, _)| (session, method))
        .collect()
}

fn on(session: &str, method: &str) -> (String, String) {
    (session.to_string(), method.to_string())
}

#[tokio::test(start_paused = true)]
async fn a_frame_runs_only_once_it_took_the_command() {
    let (sessions, mut told) = Sessions::new(None, true);
    assert_eq!(
        start_frame(&sessions, &attached("f", true), &chicago()).await,
        Ok(())
    );
    assert_eq!(
        told_so_far(&mut told),
        [on("f-session", ZONE), on("f-session", RUN)]
    );
    // One that attached already running only takes it.
    assert_eq!(
        start_frame(&sessions, &attached("g", false), &chicago()).await,
        Ok(())
    );
    assert_eq!(told_so_far(&mut told), [on("g-session", ZONE)]);
}

#[tokio::test(start_paused = true)]
async fn a_frame_that_did_not_take_the_command_is_never_run() {
    let (sessions, mut told) = Sessions::new(Some(ZONE), true);
    let failed = start_frame(&sessions, &attached("f", true), &chicago())
        .await
        .unwrap_err();
    assert!(
        failed.contains("did not take Emulation.setTimezoneOverride"),
        "{failed}"
    );
    assert!(failed.contains("already in effect"), "{failed}");
    assert_eq!(told_so_far(&mut told), [on("f-session", ZONE)]);
    // One that went away first failed nothing, and is not run either.
    let (sessions, mut told) = Sessions::new(Some(ZONE), false);
    assert_eq!(
        start_frame(&sessions, &attached("f", true), &chicago()).await,
        Ok(())
    );
    assert_eq!(told_so_far(&mut told), [on("f-session", ZONE)]);
    // One that took it but would not run fails its round as well.
    let (sessions, _told) = Sessions::new(Some(RUN), true);
    let failed = start_frame(&sessions, &attached("f", true), &chicago())
        .await
        .unwrap_err();
    assert!(
        failed.contains("did not take Runtime.runIfWaitingForDebugger"),
        "{failed}"
    );
}

#[tokio::test(start_paused = true)]
async fn each_frame_handed_over_takes_the_command_of_its_round() {
    let (hand, handed) = mpsc::unbounded_channel();
    let frames = Arc::new(watch::Sender::new(Frames::new(chicago())));
    let (sessions, mut told) = Sessions::new(None, true);
    let watching = tokio::spawn(start_each(handed, Arc::new(sessions), frames.clone()));
    let watched = CrossSiteFrames {
        frames: frames.clone(),
    };
    hand.send(attached("f", true)).unwrap();
    // It took the round's command, then ran.
    let first = told.recv().await.unwrap();
    assert_eq!(
        (first.0.as_str(), first.1.as_str(), &first.2),
        ("f-session", ZONE, &json!({"timezoneId": "America/Chicago"}))
    );
    assert_eq!(told.recv().await.unwrap().1, RUN);
    watched.set(TargetCommand::set_timezone("Europe/Paris").unwrap());
    hand.send(attached("g", true)).unwrap();
    // The hand-over ends with the page: every frame's start is through by then.
    drop(hand);
    watching.await.unwrap();
    let rest: Vec<_> = std::iter::from_fn(|| told.try_recv().ok()).collect();
    assert_eq!(
        rest,
        [
            (
                "g-session".to_string(),
                ZONE.to_string(),
                json!({"timezoneId": "Europe/Paris"})
            ),
            ("g-session".to_string(), RUN.to_string(), json!({}))
        ]
    );
    assert_eq!(watched.applied().await, Ok(()));
}

#[tokio::test]
async fn a_frame_that_did_not_take_the_command_fails_its_round_only() {
    let frames = Arc::new(watch::Sender::new(Frames::new(TargetCommand::new(
        "X.y",
        json!({}),
    ))));
    let watched = CrossSiteFrames {
        frames: frames.clone(),
    };
    assert_eq!(watched.applied().await, Ok(()));
    // Two frames on their way; the one that went away is fine, the one that refused fails the round
    // once nothing is on its way.
    frames.send_modify(|f| {
        f.started();
    });
    frames.send_modify(|f| {
        f.started();
    });
    frames.send_modify(|f| f.finished(Ok((0, Ok(())))));
    frames.send_modify(|f| f.finished(Ok((0, Err("refused".into())))));
    assert_eq!(
        watched.applied().await,
        Err(Error::Other("refused".to_string()))
    );
    // A new round starts clean, and an earlier round's frame failing later is not its failure.
    frames.send_modify(|f| {
        f.started();
    });
    watched.set(TargetCommand::set_timezone("Europe/Paris").unwrap());
    frames.send_modify(|f| f.finished(Ok((0, Err("late".into())))));
    assert_eq!(watched.applied().await, Ok(()));
    // A frame's task that failed counts against the round.
    frames.send_modify(|f| {
        f.started();
    });
    let mut failing = JoinSet::new();
    failing.spawn(async { panic!("the run panicked") });
    let joined = failing.join_next().await.unwrap();
    frames.send_modify(|f| f.finished(joined.map(|()| (1, Ok(())))));
    assert!(
        watched
            .applied()
            .await
            .unwrap_err()
            .to_string()
            .contains("the frame's task")
    );
}

/// A command a browser stood in for was sent: its session (none for the browser's own), its method
/// and its params.
type Sent = (Option<String>, String, Value);

/// A browser stood in for on a loopback port: it opens pages and answers what chromey asks of each,
/// attaches a cross-site frame to a page when asked, and tells each command it is sent, in order.
/// It refuses the time zone of the frame `frame-refusing`, which it says still exists.
struct Stand {
    url: String,
    sent: mpsc::UnboundedReceiver<Sent>,
    tell: mpsc::UnboundedSender<Value>,
}

impl Stand {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/devtools/browser/x", listener.local_addr().unwrap());
        let (sent, heard) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel::<Value>();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            let mut pages = 0;
            loop {
                let out = tokio::select! {
                    message = ws.next() => match message {
                        Some(Ok(WsMessage::Text(text))) => {
                            let command: Value = serde_json::from_str(&text).unwrap();
                            let _ = sent.send((
                                command["sessionId"].as_str().map(str::to_string),
                                command["method"].as_str().unwrap_or_default().to_string(),
                                command["params"].clone(),
                            ));
                            answer(&mut pages, &command)
                        }
                        Some(Ok(_)) => continue,
                        Some(Err(_)) | None => break,
                    },
                    told = told.recv() => match told {
                        Some(told) => vec![told],
                        None => break,
                    },
                };
                for message in out {
                    if ws
                        .send(WsMessage::Text(message.to_string().into()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        });
        Self {
            url,
            sent: heard,
            tell,
        }
    }

    /// `frame`, a cross-site frame, attached to the page of `session`, waiting for the debugger.
    fn attach_frame(&self, session: &str, frame: &str) {
        let attached = serde_json::to_value(attached(frame, true)).unwrap();
        self.tell
            .send(json!({
                "method": "Target.attachedToTarget",
                "sessionId": session,
                "params": attached
            }))
            .unwrap();
    }

    /// The commands sent from now until `method` on `session`, that one included.
    async fn until(&mut self, session: Option<&str>, method: &str) -> Vec<Sent> {
        let mut sent = Vec::new();
        loop {
            let next = self.sent.recv().await.unwrap();
            let last = next.0.as_deref() == session && next.1 == method;
            sent.push(next);
            if last {
                return sent;
            }
        }
    }
}

/// What the browser stood in for answers `command` with, in order.
fn answer(pages: &mut u32, command: &Value) -> Vec<Value> {
    let id = &command["id"];
    let session = command["sessionId"].as_str();
    match command["method"].as_str().unwrap_or_default() {
        "Target.createTarget" => {
            *pages += 1;
            let page = format!("page-{pages}");
            vec![
                json!({"method": "Target.targetCreated", "params": {"targetInfo": info(&page, "page", false)}}),
                json!({"id": id, "result": {"targetId": page}}),
            ]
        }
        "Target.attachToTarget" => {
            let page = command["params"]["targetId"].as_str().unwrap();
            let session = format!("{page}-session");
            vec![
                json!({"method": "Target.attachedToTarget", "params": {
                    "sessionId": session,
                    "targetInfo": info(page, "page", true),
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
        "Target.getTargets" => vec![
            json!({"id": id, "result": {"targetInfos": [info("frame-refusing", "iframe", true)]}}),
        ],
        ZONE if session == Some("frame-refusing-session") => vec![
            json!({"id": id, "error": {"code": -32000, "message": "Timezone override is already in effect"}}),
        ],
        _ => vec![json!({"id": id, "result": {}})],
    }
}

/// The methods `sent` on `session`, in order.
fn methods_on<'a>(session: &str, sent: &'a [Sent]) -> Vec<&'a str> {
    sent.iter()
        .filter(|(on, _, _)| on.as_deref() == Some(session))
        .map(|(_, method, _)| method.as_str())
        .collect()
}

#[tokio::test]
async fn chromey_leaves_a_handed_over_frame_waiting_until_it_took_the_command() {
    let mut stand = Stand::start().await;
    let browser = Browser::connect(stand.url.clone(), Settings::default())
        .await
        .unwrap();
    let page = browser.cdp().new_page("about:blank").await.unwrap();
    let session = page.session_id().inner().clone();
    let frames = CrossSiteFrames::start(&page, &browser, chicago())
        .await
        .unwrap();
    // The page's messages keep their order: the hand-over is the handler's before this is answered.
    page.mainframe().await.unwrap();

    // On the wire, the frame's first command is its time zone: chromey did not run it before.
    stand.attach_frame(&session, "frame-1");
    let sent = stand.until(Some("frame-1-session"), RUN).await;
    assert_eq!(methods_on("frame-1-session", &sent), [ZONE, RUN]);
    let zone = sent
        .iter()
        .find(|(on, method, _)| on.as_deref() == Some("frame-1-session") && method == ZONE)
        .unwrap();
    assert_eq!(zone.2, json!({"timezoneId": "America/Chicago"}));

    // One that refuses it, and still exists, fails the round and never runs.
    stand.attach_frame(&session, "frame-refusing");
    let mut sent = stand.until(None, "Target.getTargets").await;
    let failed = frames.applied().await.unwrap_err().to_string();
    assert!(failed.contains("already in effect"), "{failed}");
    page.execute(chromey::cdp::browser_protocol::page::BringToFrontParams::default())
        .await
        .unwrap();
    sent.extend(stand.until(Some(&session), "Page.bringToFront").await);
    assert_eq!(methods_on("frame-refusing-session", &sent), [ZONE]);

    // A page whose caller does not take its frames: chromey runs each at once, as before; and once
    // the receiver went, again.
    let other = browser.cdp().new_page("about:blank").await.unwrap();
    let session = other.session_id().inner().clone();
    stand.attach_frame(&session, "frame-2");
    let sent = stand.until(Some("frame-2-session"), RUN).await;
    assert_eq!(methods_on("frame-2-session", &sent), [RUN]);
    drop(other.take_cross_site_frames().await.unwrap());
    other.mainframe().await.unwrap();
    stand.attach_frame(&session, "frame-3");
    let sent = stand.until(Some("frame-3-session"), RUN).await;
    assert_eq!(methods_on("frame-3-session", &sent), [RUN]);
}
