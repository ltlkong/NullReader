//! What a scraper is assembled from: the interfaces a tool plugs in through.

mod error;
mod http;
mod render;
mod settings;
mod setup;

pub use self::error::ToolError;
pub use self::http::{
    BodyStream, ClientHeaders, Connections, HttpClient, HttpRequest, HttpResponse, HttpSession,
    Requester, is_client_header,
};
pub use self::render::RenderTool;
pub use self::settings::{BrowserConfig, BrowserSettings, Executable, Source};
pub(crate) use self::setup::NoSetup;
pub use self::setup::{Geolocation, NewPage, PageSetup};
