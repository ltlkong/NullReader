//! Exit traffic of a browser page, counted from the browser's network events
//! ([`cdp_pilot::Crossing`], page and cross-site frames) into the step's count
//! ([`crate::interfaces::Traffic`]) as bytes cross.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::interfaces::Traffic;
use cdp_pilot::{Crossing, Page};
use futures::StreamExt;

/// What the bytes of the page's events come to, event by event.
#[derive(Debug, Default)]
pub(crate) struct Counting {
    /// The requests answered in the browser, until each ended.
    served: HashSet<String>,
    /// What was told of each response still loading.
    told: HashMap<String, u64>,
}

impl Counting {
    /// The request `id` (the page's `Network` id) is answered in the browser: nothing of it
    /// crossed.
    pub(crate) fn served(&mut self, id: &str) {
        self.served.insert(id.to_owned());
    }

    /// The bytes `crossing` tells crossed the exit.
    pub(crate) fn crossed(&mut self, crossing: Crossing) -> u64 {
        match crossing {
            Crossing::Sent { id, headers } => {
                if self.served.contains(&id) {
                    0
                } else {
                    request_bytes(&headers)
                }
            }
            Crossing::Chunk { id, encoded } => {
                if self.served.contains(&id) {
                    return 0;
                }
                *self.told.entry(id).or_default() += encoded;
                encoded
            }
            Crossing::Finished { id, encoded } => {
                let told = self.told.remove(&id).unwrap_or(0);
                if self.served.remove(&id) {
                    0
                } else {
                    encoded.saturating_sub(told)
                }
            }
            Crossing::Failed { id } => {
                self.told.remove(&id);
                self.served.remove(&id);
                0
            }
            Crossing::Frame { bytes } => bytes,
        }
    }
}

/// A request's bytes by the headers the network stack sent.
fn request_bytes(headers: &[(String, String)]) -> u64 {
    let lines: usize = headers
        .iter()
        .map(|(name, value)| name.len() + ": ".len() + value.len() + "\r\n".len())
        .sum();
    let body = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    lines as u64 + body
}

#[derive(Debug, Default)]
struct Metered {
    /// The count of the step the page serves; none while it serves none.
    into: Option<Traffic>,
    counting: Counting,
}

fn lock(metered: &Mutex<Metered>) -> MutexGuard<'_, Metered> {
    metered
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Tells the meter of a request the page's interception answers in the browser.
#[derive(Debug, Clone)]
pub(crate) struct Served(Arc<Mutex<Metered>>);

impl Served {
    /// The request the page's `Network` domain knows as `id` is answered in the browser.
    pub(crate) fn tell(&self, id: &str) {
        lock(&self.0).counting.served(id);
    }
}

/// A browser's page's meter: hears what crosses for the page for as long as it lives, counting it
/// into its current step's count.
pub(crate) struct Meter {
    metered: Arc<Mutex<Metered>>,
    hearing: tokio::task::JoinHandle<()>,
}

impl Meter {
    /// Hear `page` from now on, counting into no step's count yet.
    pub(crate) async fn start(page: &Page) -> cdp_pilot::Result<Self> {
        let mut crossings = page.crossings().await?;
        let metered = Arc::new(Mutex::new(Metered::default()));
        let heard = metered.clone();
        let hearing = tokio::spawn(async move {
            while let Some(crossing) = crossings.next().await {
                let mut metered = lock(&heard);
                let bytes = metered.counting.crossed(crossing);
                if bytes > 0
                    && let Some(traffic) = &metered.into
                {
                    traffic.cross(bytes);
                }
            }
        });
        Ok(Self { metered, hearing })
    }

    /// What crosses from now on is counted into `traffic` (a step's), or no one's.
    pub(crate) fn count_into(&self, traffic: Option<Traffic>) {
        lock(&self.metered).into = traffic;
    }

    /// How the page's interception tells it of a request answered in the browser.
    pub(crate) fn served(&self) -> Served {
        Served(self.metered.clone())
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        self.hearing.abort();
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/traffic.rs"]
mod tests;
