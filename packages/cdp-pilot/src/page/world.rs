//! The isolated world: every script this package runs goes here, never the page's main world.

use chromey::cdp::browser_protocol::dom::{BackendNodeId, ResolveNodeParams};
use chromey::cdp::browser_protocol::page::{
    AddScriptToEvaluateOnNewDocumentParams, CreateIsolatedWorldParams, FrameId,
};
use chromey::cdp::js_protocol::runtime::{
    CallFunctionOnParams, EvaluateParams, ExecutionContextId, ReleaseObjectGroupParams,
    RemoteObject,
};
use chromey::error::CdpError;
use futures::stream::BoxStream;
use futures::{FutureExt, StreamExt};
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;

use super::session::Session;
use crate::error::{Error, Result, STALE_CONTEXT};

/// The world of the main frame's current document.
pub(crate) struct World {
    name: String,
    state: Mutex<State>,
}

struct State {
    /// The world of the current document, once made.
    context: Option<ExecutionContextId>,
    /// One item per main-frame commit: each is a new document.
    commits: BoxStream<'static, ()>,
    /// The commits read from `commits` so far.
    documents: u64,
}

impl State {
    /// Read every commit the browser told of before now (all are in the stream).
    fn catch_up(&mut self) {
        while let Some(Some(())) = self.commits.next().now_or_never() {
            self.context = None;
            self.documents += 1;
        }
    }
}

impl World {
    /// The world named `name`, kept until each of `commits`.
    pub(crate) fn new(name: String, commits: BoxStream<'static, ()>) -> Self {
        Self {
            name,
            state: Mutex::new(State {
                context: None,
                commits,
                documents: 0,
            }),
        }
    }

    /// The current document's world.
    pub(crate) async fn context<S: Session>(&self, session: &S) -> Result<ExecutionContextId> {
        let mut state = self.state.lock().await;
        state.catch_up();
        if let Some(id) = state.context {
            return Ok(id);
        }
        let id = make(session, session.main_frame().await?, &self.name).await?;
        state.context = Some(id);
        Ok(id)
    }

    /// The world of the current document of `frame`, a frame the page holds, made now on `session`,
    /// the session the frame is drawn in.
    pub(crate) async fn frame<S: Session>(
        &self,
        session: &S,
        frame: FrameId,
    ) -> Result<ExecutionContextId> {
        make(session, frame, &self.name).await
    }

    /// How many documents the main frame committed since the world was set up.
    pub(crate) async fn documents(&self) -> u64 {
        let mut state = self.state.lock().await;
        state.catch_up();
        state.documents
    }

    /// `stale` is no world of the page's any more.
    async fn forget(&self, stale: ExecutionContextId) {
        let mut state = self.state.lock().await;
        if state.context == Some(stale) {
            state.context = None;
        }
    }

    /// Evaluate `expression` in the world.
    pub(crate) async fn run<S: Session, T: DeserializeOwned>(
        &self,
        session: &S,
        expression: &str,
    ) -> Result<T> {
        let context = self.context(session).await?;
        let value = match send(session, context, expression).await {
            Err(Error::Moved(message)) if message.contains(STALE_CONTEXT) => {
                self.forget(context).await;
                send(session, self.context(session).await?, expression).await?
            }
            other => other?,
        };
        Ok(serde_json::from_value(value)?)
    }

    /// An init script: `source` run in the world of every new document of the page, before the
    /// document's own scripts.
    pub(crate) fn init_script(
        &self,
        source: &str,
    ) -> Result<AddScriptToEvaluateOnNewDocumentParams> {
        AddScriptToEvaluateOnNewDocumentParams::builder()
            .source(source)
            .world_name(self.name.clone())
            .build()
            .map_err(Error::Other)
    }
}

/// The one init script in the page's main world (`Page::add_page_script`).
pub(crate) fn page_script(source: &str) -> Result<AddScriptToEvaluateOnNewDocumentParams> {
    AddScriptToEvaluateOnNewDocumentParams::builder()
        .source(source)
        .build()
        .map_err(Error::Other)
}

/// The world named `name` of `frame`'s current document, on `session`.
async fn make<S: Session>(session: &S, frame: FrameId, name: &str) -> Result<ExecutionContextId> {
    let params = CreateIsolatedWorldParams::builder()
        .frame_id(frame)
        .world_name(name)
        .build()
        .map_err(Error::Other)?;
    Ok(session.call(params).await?.execution_context_id)
}

/// Evaluate `expression` in `context`, a world of a document read once.
pub(crate) async fn run_in<S: Session, T: DeserializeOwned>(
    session: &S,
    context: ExecutionContextId,
    expression: &str,
) -> Result<T> {
    Ok(serde_json::from_value(
        send(session, context, expression).await?,
    )?)
}

/// Run `function` on the element `node` of the document of `context`, the element resolved into
/// that world, kept in `group` until it is let go ([`release`]).
pub(crate) async fn call_on<S: Session>(
    session: &S,
    context: ExecutionContextId,
    node: BackendNodeId,
    group: &str,
    function: &str,
) -> Result<()> {
    let resolve = ResolveNodeParams::builder()
        .backend_node_id(node)
        .execution_context_id(context)
        .object_group(group)
        .build();
    let element = session
        .call(resolve)
        .await?
        .object
        .object_id
        .ok_or_else(|| Error::Other("the element was resolved to no object".into()))?;
    let call = CallFunctionOnParams::builder()
        .function_declaration(function)
        .object_id(element)
        .return_by_value(true)
        .build()
        .map_err(Error::Other)?;
    let called = session.call(call).await?;
    if let Some(exception) = called.exception_details {
        return Err(CdpError::JavascriptException(Box::new(exception)).into());
    }
    Ok(())
}

/// Let go of the elements of `group` ([`call_on`]).
pub(crate) async fn release<S: Session>(session: &S, group: &str) -> Result<()> {
    session
        .call(ReleaseObjectGroupParams::new(group))
        .await
        .map(|_| ())
}

async fn send<S: Session>(
    session: &S,
    context: ExecutionContextId,
    expression: &str,
) -> Result<serde_json::Value> {
    let params = EvaluateParams::builder()
        .expression(expression)
        .context_id(context)
        .await_promise(true)
        .return_by_value(true)
        .build()
        .map_err(Error::Other)?;
    let evaluated = session.call(params).await?;
    if let Some(exception) = evaluated.exception_details {
        return Err(CdpError::JavascriptException(Box::new(exception)).into());
    }
    value_of(evaluated.result)
}

/// A script's value, as the browser returned it by value.
fn value_of(result: RemoteObject) -> Result<serde_json::Value> {
    if let Some(unserializable) = result.unserializable_value {
        return Err(Error::Other(format!(
            "the script's value is none JSON holds: {}",
            unserializable.inner()
        )));
    }
    if result.object_id.is_some() {
        return Err(Error::Other(
            "the script's value was not returned by value".into(),
        ));
    }
    Ok(result.value.unwrap_or_default())
}

#[cfg(test)]
#[path = "../../tests/unit/page/world.rs"]
mod tests;
