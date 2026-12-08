//! The package's page events as the engines', the same for a browser's page and a renderer's.

use futures::StreamExt;

use super::kind::kind_of;
use super::navigate::net_kind;
use crate::engine::live::{DocumentFailure, PageEvent, PageEvents};
use crate::interfaces::NetError;
use crate::judge::Ended;
use crate::judge::{Listing, RequestKind};

/// A request failed because its connection or HTTP/2 stream was reset, as the browser's error
/// says ([`net_kind`]).
fn is_reset(error: &str) -> bool {
    net_kind(error) == Some(NetError::Reset)
}

fn page_event(event: cdp_pilot::PageEvent) -> PageEvent {
    use cdp_pilot::PageEvent as E;
    match event {
        E::RequestSent {
            id,
            url,
            kind,
            headers,
            document,
        } => PageEvent::RequestSent {
            id,
            url,
            kind: kind.map_or(RequestKind::Other, kind_of),
            headers,
            document: Some(document),
            listing: Listing::Clear,
        },
        E::RequestRedirected {
            id,
            status,
            headers,
        } => PageEvent::RequestRedirected {
            id,
            status,
            headers,
        },
        E::ReplyBegan {
            id,
            status,
            headers,
        } => PageEvent::ReplyBegan {
            id,
            status,
            headers,
        },
        E::RequestEnded {
            id,
            status,
            headers,
            error,
        } => PageEvent::RequestEnded {
            id,
            ended: match (status, error) {
                (Some(status), _) => Ended {
                    headers,
                    ..Ended::answered(status)
                },
                (None, Some(error)) => Ended::failed(is_reset(&error)),
                // Ended with no reply the tool told: no status is known.
                (None, None) => Ended::default(),
            },
        },
        E::DocumentFailed {
            url,
            status,
            error,
            bodyless,
        } => PageEvent::DocumentFailed(DocumentFailure {
            url,
            status,
            error,
            bodyless,
        }),
        E::NavigationStarted => PageEvent::NavigationStarted,
        E::NavigationEnded => PageEvent::NavigationEnded,
        E::Committed { url, error_page } => PageEvent::Committed { url, error_page },
        E::DomContentLoaded => PageEvent::DomContentLoaded,
        E::Loaded => PageEvent::Loaded,
        E::FrameAt { frame, url } => PageEvent::FrameAt { frame, url },
        E::FrameGone { frame } => PageEvent::FrameGone { frame },
    }
}

/// The page's events from now on, as the engines'.
pub(super) fn base(events: cdp_pilot::PageEvents) -> PageEvents {
    events.map(page_event).boxed()
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/events.rs"]
mod tests;
