//! What the batch module's tests and the intake's share.

use nr_shared::model::Country;
use std::sync::Arc;

use nr_shared::model::{BatchSpec, BatchUrl, ProxyKind, TaskId, TaskSpec, TaskTypeSpec};
use nr_shared::proxy_pool::HeldSeeds;
use nr_shared::time::Clock;
use nr_testing::proxy_pool::MemoryProxyStore;

use crate::services::batch::BatchService;
use crate::services::choice::sample::seed;
use crate::services::parent::sample::{T0, making, parent};
use crate::services::requests::Countries;

/// The batch of `urls`, each kept as sent and as cleaned (as it is), made at [`T0`] in the
/// deployment's default country, its request naming none.
pub(crate) fn batch_task(id: TaskId, urls: &[&str]) -> TaskSpec {
    let kind = TaskTypeSpec::Batch(BatchSpec {
        urls: urls.iter().map(|url| batch_url(url, url)).collect(),
    });
    parent(id, urls[0], kind)
}

/// An address of a batch, `sent` and cleaned to `url`.
pub(crate) fn batch_url(sent: &str, url: &str) -> BatchUrl {
    BatchUrl {
        sent: sent.to_owned(),
        url: url.to_owned(),
        origin: url::Url::parse(url).unwrap().origin().ascii_serialization(),
    }
}

/// The batch module, its exits one ISP seed that comes out in Germany, the deployment's default
/// country the US.
pub(crate) fn batch_service() -> BatchService {
    let clock = Clock::simulated(T0);
    let mut germany = seed("isp-de", ProxyKind::Isp).state;
    if let Some(place) = germany.exit_place.as_mut() {
        place.country = Some(Country::from_static("DE"));
    }
    let store = MemoryProxyStore::new(clock).with(germany);
    let countries = Countries {
        seeds: HeldSeeds::new(Arc::new(store)),
        use_local: false,
        default: Country::from_static("US"),
    };
    BatchService::new(making(), countries)
}
