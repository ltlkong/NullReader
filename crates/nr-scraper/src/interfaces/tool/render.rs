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

    /// Its DevTools address, found anew for each connection: a `ws://` or `wss://` URL, or an
    /// `http(s)://` one whose `/json/version` is read as it is connected to.
    async fn endpoint(&self) -> Result<String, ToolError>;

    /// The most pages it renders at once, when it has a limit of its own.
    fn most_tabs(&self) -> Option<usize> {
        None
    }

    /// The action verbs its pages run (`Renderer::acts`); the light engine leaves `reload` and
    /// `visit` out whatever it lists (a renderer runs neither).
    fn acts(&self) -> &'static [Verb];

    /// It lays its pages out (`Renderer::lays_out`).
    fn lays_out(&self) -> bool;

    /// It gives the elements of a shadow tree that tree's style rules alone, as a browser does
    /// (`Renderer::scopes_styles`).
    fn scopes_styles(&self) -> bool {
        true
    }

    /// One connection to it holds more than one browser context at once.
    fn many_contexts(&self) -> bool {
        true
    }

    /// A call the tool refused or does not support, doing `what`: what it is to the step.
    fn refused(&self, what: &str, err: &dyn Display) -> ScrapeError;
}
