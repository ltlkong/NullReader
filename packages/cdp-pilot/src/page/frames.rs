//! Cross-site iframes run in their own process and CDP target.

use std::sync::{Arc, Mutex};

use chromey::cdp::browser_protocol::emulation::SetTimezoneOverrideParams;
use chromey::cdp::browser_protocol::target::{
    AttachToTargetParams, EventAttachedToTarget, EventDetachedFromTarget,
    EventReceivedMessageFromTarget, EventTargetDestroyed, FilterEntry, GetTargetsParams,
    TargetFilter, TargetId,
};
use chromey::error::CdpError;
use chromey::types::MethodId;
use chromey::{Command, Method};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::JoinSet;

use super::Page;
use crate::browser::Browser;
use crate::error::{Error, Result};
use crate::helpers::AbortOnDrop;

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

    /// The whole CDP message `Target.sendMessageToTarget` carries.
    fn message(&self) -> String {
        serde_json::json!({ "id": 1, "method": self.method, "params": self.params }).to_string()
    }
}

/// `Target.sendMessageToTarget`: `message` is a whole CDP command, run on the target of
/// `session_id`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SendMessageToTarget {
    pub(crate) message: String,
    pub(crate) session_id: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SendMessageToTargetReturns {}

impl Method for SendMessageToTarget {
    fn identifier(&self) -> MethodId {
        "Target.sendMessageToTarget".into()
    }
}

impl Command for SendMessageToTarget {
    type Response = SendMessageToTargetReturns;
}

/// A frame's run: the round it was for, and whether the frame took it.
type Outcome = (u64, std::result::Result<(), String>);

/// What became of the command in the page's frames.
#[derive(Debug, Default)]
struct Frames {
    /// The round the command is for: what frames of an earlier command come to is not this one's.
    round: u64,
    /// Frames whose command is on its way.
    pending: usize,
    /// The first frame of this round that did not take it, and why.
    failed: Option<String>,
}

impl Frames {
    fn started(&mut self) {
        self.pending += 1;
    }

    /// A frame's run came to an end: its outcome, with the round it was for.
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

    fn next_round(&mut self) {
        self.round += 1;
        self.failed = None;
    }
}

/// A command given to each cross-site frame of the page as it attaches, for as long as this lives.
pub struct CrossSiteFrames {
    command: Arc<Mutex<TargetCommand>>,
    frames: Arc<watch::Sender<Frames>>,
    _watch: AbortOnDrop<()>,
}

impl std::fmt::Debug for CrossSiteFrames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrossSiteFrames")
            .field("command", &self.command)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl CrossSiteFrames {
    pub(crate) async fn watch(page: &Page, command: TargetCommand) -> Result<Self> {
        let mut attached = page
            .session
            .page
            .event_listener::<EventAttachedToTarget>()
            .await?;
        let browser = page.session.browser.clone();
        let command = Arc::new(Mutex::new(command));
        let frames = Arc::new(watch::Sender::new(Frames::default()));
        let (current, told) = (command.clone(), frames.clone());
        let watch = tokio::spawn(async move {
            // Dropped with the watch, which stops the frames' runs with it.
            let mut running = JoinSet::new();
            loop {
                tokio::select! {
                    event = attached.next() => {
                        let Some(event) = event else { break };
                        if event.target_info.r#type != "iframe" {
                            continue;
                        }
                        let command = current.lock().expect("current lock").clone();
                        told.send_modify(Frames::started);
                        let round = told.borrow().round;
                        let (browser, frame) = (browser.clone(), event.target_info.target_id.clone());
                        running.spawn(async move {
                            (round, run(&browser, frame, &command).await)
                        });
                    }
                    Some(done) = running.join_next() => told.send_modify(|f| f.finished(done)),
                }
            }
            while let Some(done) = running.join_next().await {
                told.send_modify(|f| f.finished(done));
            }
        });
        Ok(Self {
            command,
            frames,
            _watch: AbortOnDrop(watch),
        })
    }

    /// The command from now on: frames that attach from now on get it, and what became of earlier
    /// ones no longer counts.
    pub fn set(&self, command: TargetCommand) {
        *self.command.lock().expect("command lock") = command;
        self.frames.send_modify(Frames::next_round);
    }

    /// Once no frame's command is on its way.
    ///
    /// # Errors
    /// [`Error::Other`], saying why, when a frame of this round that still exists did not take the
    /// command (the first such).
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

/// What the frame answered to [`TargetCommand::message`]: None for anything else.
fn answer(message: &str) -> Option<std::result::Result<(), String>> {
    #[derive(Deserialize)]
    struct Answer {
        id: Option<u64>,
        error: Option<serde_json::Value>,
    }
    let answer: Answer = serde_json::from_str(message).ok()?;
    (answer.id == Some(1)).then(|| match answer.error {
        None => Ok(()),
        Some(error) => Err(format!("the frame refused it: {error}")),
    })
}

/// Run `command` in `frame`: Ok when it took it or went away first.
async fn run(
    browser: &Browser,
    frame: TargetId,
    command: &TargetCommand,
) -> std::result::Result<(), String> {
    match try_run(browser, &frame, command).await {
        Ok(()) => Ok(()),
        Err(err) => match exists(browser, &frame).await {
            Ok(false) => Ok(()),
            Ok(true) => Err(format!(
                "a cross-site frame did not take {}: {err}",
                command.method
            )),
            Err(lost) => Err(format!(
                "a cross-site frame did not take {} ({err}), and the browser does not say whether it still exists: {lost}",
                command.method
            )),
        },
    }
}

/// Ok once the frame answered the command, or went away before it could.
async fn try_run(browser: &Browser, frame: &TargetId, command: &TargetCommand) -> Result<()> {
    let cdp = browser.cdp();
    // Listening before anything is sent: no answer can come first.
    let mut answers = cdp
        .event_listener::<EventReceivedMessageFromTarget>()
        .await?;
    let mut detached = cdp.event_listener::<EventDetachedFromTarget>().await?;
    let mut destroyed = cdp.event_listener::<EventTargetDestroyed>().await?;
    let attach = AttachToTargetParams::builder()
        .target_id(frame.clone())
        .flatten(false)
        .build()
        .map_err(Error::Other)?;
    let session = browser.call(attach).await?.session_id;
    browser
        .call(SendMessageToTarget {
            message: command.message(),
            session_id: session.inner().clone(),
        })
        .await?;
    loop {
        tokio::select! {
            Some(answered) = answers.next() => {
                if answered.session_id != session {
                    continue;
                }
                if let Some(answered) = answer(&answered.message) {
                    return answered.map_err(Error::Message);
                }
            }
            Some(gone) = detached.next() => {
                if gone.session_id == session {
                    return Ok(());
                }
            }
            Some(gone) = destroyed.next() => {
                if gone.target_id == *frame {
                    return Ok(());
                }
            }
            else => return Err(CdpError::msg("the browser's events ended").into()),
        }
    }
}

/// Whether `frame` is still one of the browser's targets.
async fn exists(browser: &Browser, frame: &TargetId) -> Result<bool> {
    let every = GetTargetsParams::builder()
        .filter(TargetFilter::new(vec![FilterEntry::default()]))
        .build();
    let targets = browser.call(every).await?.target_infos;
    Ok(targets.iter().any(|t| t.target_id == *frame))
}

#[cfg(test)]
#[path = "../../tests/unit/page/frames.rs"]
mod tests;
