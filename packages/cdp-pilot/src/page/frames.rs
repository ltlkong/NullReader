//! Cross-site iframes run in their own process and CDP target: a page's emulation is not theirs.
//! Each is handed over by chromey as it attaches, waiting for the debugger, and runs only once it
//! took the page's command on the session it attached on.

use std::sync::Arc;

use async_trait::async_trait;
use chromey::cdp::browser_protocol::emulation::SetTimezoneOverrideParams;
use chromey::cdp::browser_protocol::target::{
    EventAttachedToTarget, FilterEntry, GetTargetsParams, SessionId, TargetFilter, TargetId,
};
use chromey::cdp::js_protocol::runtime::RunIfWaitingForDebuggerParams;
use chromey::types::MethodId;
use chromey::{Command, Method};
use serde::{Serialize, Serializer};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use super::Page;
use crate::browser::{Browser, WeakBrowser};
use crate::error::{Error, Result};

/// A command as a frame's own session takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetCommand {
    method: String,
    params: serde_json::Value,
}

impl TargetCommand {
    /// `method` (`Domain.command`) with `params`.
    pub fn new(method: impl Into<String>, params: serde_json::Value) -> Self {
        Self {
            method: method.into(),
            params,
        }
    }

    /// `Emulation.setTimezoneOverride`: the frame's documents tell `zone` (IANA) as their time
    /// zone.
    ///
    /// # Errors
    /// [`Error::Other`] when the command does not serialize to JSON, which a time zone's always
    /// does.
    pub fn set_timezone(zone: &str) -> Result<Self> {
        let command = SetTimezoneOverrideParams::new(zone);
        Ok(Self::new(
            command.identifier(),
            serde_json::to_value(&command)?,
        ))
    }

    /// `Runtime.runIfWaitingForDebugger`: a frame waiting for the debugger runs.
    fn run() -> Self {
        Self::new(
            RunIfWaitingForDebuggerParams::IDENTIFIER,
            serde_json::json!({}),
        )
    }
}

/// A command sent as it is: its method, and its params as they are.
struct AsIs<'a>(&'a TargetCommand);

impl Serialize for AsIs<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.params.serialize(serializer)
    }
}

impl Method for AsIs<'_> {
    fn identifier(&self) -> MethodId {
        self.0.method.clone().into()
    }
}

impl Command for AsIs<'_> {
    type Response = serde_json::Value;
}

/// A frame's start: the round it was for, and whether the frame took the command.
type Outcome = (u64, std::result::Result<(), String>);

/// The command the page's frames are given, and what became of it.
#[derive(Debug)]
struct Frames {
    /// What each frame that attaches from now on takes before it runs.
    command: TargetCommand,
    /// The round the command is for: what frames of an earlier command come to is not this one's.
    round: u64,
    /// Frames whose start is on its way.
    pending: usize,
    /// The first frame of this round that did not take it, and why.
    failed: Option<String>,
}

impl Frames {
    fn new(command: TargetCommand) -> Self {
        Self {
            command,
            round: 0,
            pending: 0,
            failed: None,
        }
    }

    /// A frame's start began: the command it takes, and the round it is for.
    fn started(&mut self) -> (u64, TargetCommand) {
        self.pending += 1;
        (self.round, self.command.clone())
    }

    /// A frame's start came to an end: its outcome, with the round it was for.
    fn finished(&mut self, done: std::result::Result<Outcome, tokio::task::JoinError>) {
        self.pending -= 1;
        let (round, outcome) =
            done.unwrap_or_else(|e| (self.round, Err(format!("the frame's task: {e}"))));
        if let Err(why) = outcome
            && round == self.round
        {
            self.failed.get_or_insert(why);
        }
    }

    fn next_round(&mut self, command: TargetCommand) {
        self.command = command;
        self.round += 1;
        self.failed = None;
    }
}

/// A command each cross-site frame of the page takes before it runs, as it attaches, for as long as
/// the page lives: a frame waits for it, so the watch ends only with the page.
#[derive(Debug)]
pub struct CrossSiteFrames {
    frames: Arc<watch::Sender<Frames>>,
}

impl CrossSiteFrames {
    pub(crate) async fn watch(page: &Page, command: TargetCommand) -> Result<Self> {
        Self::start(&page.session.page, &page.session.browser, command).await
    }

    async fn start(
        page: &chromey::Page,
        browser: &Browser,
        command: TargetCommand,
    ) -> Result<Self> {
        let handed = page.take_cross_site_frames().await?;
        let frames = Arc::new(watch::Sender::new(Frames::new(command)));
        let starter = Starter {
            page: page.clone(),
            browser: browser.downgrade(),
        };
        tokio::spawn(start_each(handed, Arc::new(starter), frames.clone()));
        Ok(Self { frames })
    }

    /// The command from now on: frames that attach from now on take it, and what became of earlier
    /// ones no longer counts.
    pub fn set(&self, command: TargetCommand) {
        self.frames.send_modify(|f| f.next_round(command));
    }

    /// Once no frame's start is on its way.
    ///
    /// # Errors
    /// [`Error::Other`], saying why, when a frame of this round that still exists did not take the
    /// command (the first such): it is left waiting, never run without it.
    pub async fn applied(&self) -> Result<()> {
        let mut frames = self.frames.subscribe();
        let frames = frames
            .wait_for(|f| f.pending == 0)
            .await
            .map_err(|_| Error::Other("the frames' watch ended".into()))?;
        frames
            .failed
            .clone()
            .map_or(Ok(()), |why| Err(Error::Other(why)))
    }
}

/// Start each frame chromey hands over (`handed`) as it comes, each in a task of its own, until the
/// page's target ends the hand-over; what each came to is told to `frames`.
async fn start_each<S: FrameStart>(
    mut handed: mpsc::UnboundedReceiver<EventAttachedToTarget>,
    on: Arc<S>,
    frames: Arc<watch::Sender<Frames>>,
) {
    let mut running = JoinSet::new();
    loop {
        tokio::select! {
            frame = handed.recv() => {
                let Some(frame) = frame else { break };
                let mut given = None;
                frames.send_modify(|f| given = Some(f.started()));
                let (round, command) = given.expect("send_modify runs its closure");
                let on = on.clone();
                running.spawn(async move {
                    (round, start_frame(on.as_ref(), &frame, &command).await)
                });
            }
            Some(finished) = running.join_next() => frames.send_modify(|f| f.finished(finished)),
        }
    }
    while let Some(finished) = running.join_next().await {
        frames.send_modify(|f| f.finished(finished));
    }
}

/// What a frame chromey handed over is started through.
#[async_trait]
trait FrameStart: Send + Sync + 'static {
    /// `command` run on `session`, the session a frame attached on.
    async fn send(&self, session: &SessionId, command: &TargetCommand) -> Result<()>;

    /// Whether `frame` is still one of the browser's targets.
    async fn exists(&self, frame: &TargetId) -> Result<bool>;
}

/// The page a frame was handed over by, and its browser.
struct Starter {
    page: chromey::Page,
    /// Not kept open for the watch, which lives as long as the page.
    browser: WeakBrowser,
}

#[async_trait]
impl FrameStart for Starter {
    async fn send(&self, session: &SessionId, command: &TargetCommand) -> Result<()> {
        match self.page.execute_on(session.clone(), AsIs(command)).await {
            Ok(_) => Ok(()),
            Err(err) => Err(match self.browser.upgrade() {
                Some(browser) => browser.noted(&command.method, err.into()),
                None => err.into(),
            }),
        }
    }

    async fn exists(&self, frame: &TargetId) -> Result<bool> {
        let browser = self
            .browser
            .upgrade()
            .ok_or_else(|| Error::Transport("the browser was let go of".into()))?;
        let every = GetTargetsParams::builder()
            .filter(TargetFilter::new(vec![FilterEntry::default()]))
            .build();
        let targets = browser.call(every).await?.target_infos;
        Ok(targets.iter().any(|t| t.target_id == *frame))
    }
}

/// Start `frame`: `command` on its own session, then, once it took it, it runs (one that attached
/// already running only takes it). Ok when it took it, or went away first. One that still exists
/// and did not take it is left waiting: it never runs without it.
async fn start_frame(
    on: &impl FrameStart,
    frame: &EventAttachedToTarget,
    command: &TargetCommand,
) -> std::result::Result<(), String> {
    let run = TargetCommand::run();
    let mut steps = vec![command];
    if frame.waiting_for_debugger {
        steps.push(&run);
    }
    for step in steps {
        let Err(err) = on.send(&frame.session_id, step).await else {
            continue;
        };
        return match on.exists(&frame.target_info.target_id).await {
            Ok(false) => Ok(()),
            Ok(true) => Err(format!(
                "a cross-site frame did not take {}: {err}",
                step.method
            )),
            Err(lost) => Err(format!(
                "a cross-site frame did not take {} ({err}), and the browser does not say whether it still exists: {lost}",
                step.method
            )),
        };
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/page/frames.rs"]
mod tests;
