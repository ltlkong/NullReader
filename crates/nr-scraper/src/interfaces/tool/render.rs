//! A renderer's adaptor ([`RenderTool`]): what is its tool's own.

use std::fmt::Display;

use async_trait::async_trait;
use nr_shared::model::Verb;

use crate::interfaces::ScrapeError;
use crate::interfaces::tool::ToolError;

/// A renderer's adaptor: what is the tool's own.
#[async_trait]
pub trait RenderTool: Send + Sync + 'static {
    /// Its name, in what its failures say.
    fn name(&self) -> &'static str;

    /// Its DevTools address, a `ws://` or `wss://` URL, found anew for each connection.
    async fn endpoint(&self) -> Result<String, ToolError>;

    /// The most pages it renders at once, when it has a limit of its own.
    fn most_tabs(&self) -> Option<usize> {
        None
    }

    /// The action verbs its pages run (`Renderer::acts`).
    fn acts(&self) -> &'static [Verb];

    /// It lays its pages out (`Renderer::lays_out`).
    fn lays_out(&self) -> bool;

    /// One connection to it holds more than one browser context at once.
    fn many_contexts(&self) -> bool {
        true
    }

    /// A call the tool refused or does not support, doing `what`: what it is to the step.
    fn refused(&self, what: &str, err: &dyn Display) -> ScrapeError;
}
