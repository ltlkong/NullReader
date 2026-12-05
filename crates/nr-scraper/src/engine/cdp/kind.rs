//! The CDP resource types as the engines' one request kind ([`crate::judge::RequestKind`]), both
//! ways, in one place.

use crate::judge::RequestKind;
use cdp_pilot::ResourceType;

/// What a request of this CDP type is for, as its tool names it, among the page's events or paused.
pub(super) fn kind_of(kind: ResourceType) -> RequestKind {
    match kind {
        ResourceType::Document => RequestKind::Document,
        ResourceType::Stylesheet => RequestKind::Style,
        ResourceType::Image => RequestKind::Image,
        ResourceType::Media => RequestKind::Media,
        ResourceType::Font => RequestKind::Font,
        ResourceType::Script => RequestKind::Script,
        ResourceType::TextTrack => RequestKind::TextTrack,
        ResourceType::Xhr | ResourceType::Fetch => RequestKind::Data,
        ResourceType::WebSocket => RequestKind::Socket,
        ResourceType::Manifest => RequestKind::Manifest,
        ResourceType::Ping | ResourceType::CspViolationReport => RequestKind::Ping,
        ResourceType::Prefetch
        | ResourceType::EventSource
        | ResourceType::SignedExchange
        | ResourceType::Preflight
        | ResourceType::FedCm
        | ResourceType::Other => RequestKind::Other,
    }
}

/// The CDP types a page pauses for a kind.
pub(super) fn resource_types(kind: RequestKind) -> &'static [ResourceType] {
    match kind {
        RequestKind::Document => &[ResourceType::Document],
        RequestKind::Script => &[ResourceType::Script],
        RequestKind::Style => &[ResourceType::Stylesheet],
        RequestKind::Image => &[ResourceType::Image],
        RequestKind::Media => &[ResourceType::Media],
        RequestKind::Font => &[ResourceType::Font],
        RequestKind::Prefetch => &[ResourceType::Fetch],
        RequestKind::Data => &[ResourceType::Xhr, ResourceType::Fetch],
        RequestKind::Ping => &[ResourceType::Ping, ResourceType::CspViolationReport],
        RequestKind::Other => &[ResourceType::Other],
        RequestKind::TextTrack | RequestKind::Manifest | RequestKind::Socket => &[],
    }
}
