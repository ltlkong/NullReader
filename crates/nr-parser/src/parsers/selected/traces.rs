//! What the sites keep of the elements selectors found ([`nr_shared::element_traces`]), read before
//! a page's selectors are read and kept after.

use nr_shared::element_traces::{KEPT_MS, KeptElement, LearnedElement, selector_key};
use nr_shared::error::chain;
use nr_shared::model::SiteKeys;
use url::Url;
use url_templates::AddressShape;

use super::reads::Learned;
use crate::{Asked, ElementTraces, ParseError};

/// The traces of one page's selectors: where its site keeps them, and each selector's key.
pub(crate) struct PageTraces {
    /// Its site's origin and the places on it; none for a page with no site or address (a file
    /// uploaded), which neither reads nor keeps any.
    at: Option<(String, Vec<String>)>,
    /// Each selector's key; none for every selector of a page with no traces.
    pub keys: Vec<Option<String>>,
}

impl PageTraces {
    /// Where `asked`'s page keeps what it teaches of its selectors.
    ///
    /// # Errors
    /// [`ParseError::Convert`] for a task's address that does not read.
    pub(crate) fn of(asked: &Asked) -> Result<Self, ParseError> {
        let (Some(site), Some(url)) = (&asked.site, &asked.url) else {
            return Ok(Self {
                at: None,
                keys: vec![None; asked.selectors.len()],
            });
        };
        let places = places_of(site, url).ok_or_else(|| {
            ParseError::convert(format!(
                "selected: the task's address {url:?} does not read"
            ))
        })?;
        let keys = asked
            .selectors
            .values()
            .map(|selector| selector.query().map(selector_key))
            .collect();
        Ok(Self {
            at: Some((site.origin.clone(), places)),
            keys,
        })
    }

    /// What the site keeps of each selector, in the selectors' order: none kept for one with no
    /// key.
    ///
    /// # Errors
    /// [`ParseError::Convert`] when the traces were not read: a page is then not read.
    pub(crate) async fn read(
        &self,
        traces: &ElementTraces,
    ) -> Result<Vec<KeptElement>, ParseError> {
        let Some((origin, places)) = &self.at else {
            return Ok(self.keys.iter().map(|_| KeptElement::default()).collect());
        };
        let read: Vec<String> = self.keys.iter().flatten().cloned().collect();
        let mut kept = traces
            .store
            .read(origin, places, &read)
            .await
            .map_err(|err| {
                ParseError::convert_on("selected: the element traces were not read", err)
            })?
            .into_iter();
        Ok(self
            .keys
            .iter()
            .map(|key| key.as_ref().and_then(|_| kept.next()).unwrap_or_default())
            .collect())
    }

    /// Keep what the page taught at its first place; what cannot be kept is said and dropped.
    pub(crate) async fn keep(&self, traces: &ElementTraces, learned: &[LearnedElement]) {
        let Some((origin, places)) = &self.at else {
            return;
        };
        if learned.is_empty() {
            return;
        }
        let forgotten_at_ms = traces.clock.now_ms() + KEPT_MS;
        if let Err(err) = traces
            .store
            .keep(origin, &places[0], learned, forgotten_at_ms)
            .await
        {
            tracing::error!(
                origin = %origin, error = %chain(&err),
                "what a page taught of its selectors was not kept"
            );
        }
    }
}

/// What a page taught of the selector `key`, as it is kept.
pub(crate) fn to_keep(
    key: String,
    learned: Learned,
    kept: &KeptElement,
    now_ms: u64,
) -> Option<LearnedElement> {
    let half = KEPT_MS / 2;
    let unchanged = |trace: &_| {
        kept.place == 0
            && kept.trace.as_ref().is_some_and(|k| {
                &k.trace == trace && k.forgotten_at_ms.saturating_sub(now_ms) > half
            })
    };
    let trace = learned.trace.filter(|trace| !unchanged(trace));
    (trace.is_some() || learned.presence.is_some()).then_some(LearnedElement {
        selector: key,
        trace,
        presence: learned.presence,
    })
}

/// The places on `site` a page at `url` keeps its element traces at, the first written, a later one
/// read when the first keeps none of a selector's fields; none for an address that does not read.
fn places_of(site: &SiteKeys, url: &str) -> Option<Vec<String>> {
    let url = Url::parse(url).ok()?;
    let shape = AddressShape::of(&url).text();
    Some(site.template.iter().cloned().chain([shape]).collect())
}
