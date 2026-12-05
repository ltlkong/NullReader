//! Which `wreq-util` profile reproduces a browser.

use std::sync::LazyLock;

use nr_scraper::interfaces::bundle::{Http2, Priority, Tls, Transport};
use serde::Deserialize;
use wreq::header::OrigHeaderMap;
use wreq::http2::{StreamDependency, StreamId};
use wreq_util::{Emulation, Platform, Profile};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// `wreq-util`'s name (`chrome_154`).
    profile: String,
    tls: Tls,
    http2: Wire,
}

/// The HTTP/2 fingerprint a profile fixes; the HEADERS priority it does not.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wire {
    pub settings: Vec<(u16, u32)>,
    pub window_update: u32,
    pub pseudo_header_order: String,
}

impl Wire {
    fn of(http2: &Http2) -> Self {
        Self {
            settings: http2.settings.clone(),
            window_update: http2.window_update,
            pseudo_header_order: http2.pseudo_header_order.clone(),
        }
    }
}

pub(super) struct Transports(Vec<(Profile, Entry)>);

static TABLE: LazyLock<Transports> = LazyLock::new(|| {
    let entries: Vec<Entry> =
        serde_json::from_str(include_str!("transports.json")).expect("transports.json");
    Transports(
        entries
            .into_iter()
            .map(|entry| {
                let profile =
                    serde_json::from_value(serde_json::Value::String(entry.profile.clone()))
                        .unwrap_or_else(|_| {
                            panic!("transports.json: unknown profile {}", entry.profile)
                        });
                (profile, entry)
            })
            .collect(),
    )
});

impl Transports {
    pub(super) fn get() -> &'static Self {
        &TABLE
    }

    /// The profile whose wire fingerprint is `transport`'s.
    pub(super) fn find(&self, transport: &Transport) -> Option<Profile> {
        let wire = Wire::of(&transport.http2);
        self.0
            .iter()
            .find(|(_, e)| e.tls == transport.tls && e.http2 == wire)
            .map(|(profile, _)| *profile)
    }
}

/// `profile`'s TLS and HTTP/2 with `priority` on HEADERS, and no headers of its own.
pub(super) fn emulation(profile: Profile, priority: Option<Priority>) -> wreq::Emulation {
    let mut emulation: wreq::Emulation = wreq::IntoEmulation::into_emulation(
        Emulation::builder()
            .profile(profile)
            // The platform only changes a profile's headers, left out here.
            .platform(Platform::Linux)
            .headers(false)
            .build(),
    );
    emulation.headers.clear();
    emulation.orig_headers = OrigHeaderMap::new();
    if let Some(http2) = emulation.http2_options.as_mut() {
        // The wire carries the weight minus one.
        http2.headers_stream_dependency = priority.map(|p| {
            StreamDependency::new(
                StreamId::from(p.depends_on),
                (p.weight.clamp(1, 256) - 1) as u8,
                p.exclusive,
            )
        });
    }
    emulation
}

#[cfg(test)]
include!("../../../tests/support/wreq/fetch/transport.rs");
