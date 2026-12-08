//! The storage layer's own types: the handle a service starts with ([`Stores`]), the failure of
//! every storage interface ([`BusError`]), what a store's follower hears ([`Heard`]), and the two
//! interfaces that are nothing but their store: counts by minute ([`MinuteCountStore`]) and leases
//! ([`LeaseStore`]).

mod counts;
mod error;
mod heard;
mod lease;

use std::sync::Arc;

pub use counts::MinuteCountStore;
pub use error::BusError;
pub use heard::{Changes, Hear, Heard, changes};
pub use lease::LeaseStore;

use crate::config::InfraConfig;
use crate::element_traces::ElementTraceStore;
use crate::learning::LearningStore;
use crate::proxy_pool::ProxyStore;
use crate::registry::RegistryStore;
use crate::resources::ResourceHeadStore;
use crate::sched::TimetableStore;
use crate::seed::SeedStore;
use crate::sessions::SessionStore;
use crate::tasks::Tasks;
use crate::templates::TemplateStore;
use crate::time::Clock;
use crate::valkey::{
    Kv, ValkeyElementTraceStore, ValkeyLearningStore, ValkeyLeaseStore, ValkeyMinuteCountStore,
    ValkeyProxyStore, ValkeyRegistryStore, ValkeyResourceHeadStore, ValkeySeedStore,
    ValkeySessionStore, ValkeyTaskStore, ValkeyTemplateStore, ValkeyTimetableStore,
};

/// Every storage interface a service uses, on one Valkey connection, and the clock the process
/// reads the time by.
#[derive(Clone)]
pub struct Stores {
    kv: Kv,
    clock: Clock,
    registry: Arc<dyn RegistryStore>,
    seeds: Arc<dyn SeedStore>,
    sessions: Arc<dyn SessionStore>,
    resources: Arc<dyn ResourceHeadStore>,
    templates: Arc<dyn TemplateStore>,
    learning: Arc<dyn LearningStore>,
    element_traces: Arc<dyn ElementTraceStore>,
    proxies: Arc<dyn ProxyStore>,
    leases: Arc<dyn LeaseStore>,
    minute_counts: Arc<dyn MinuteCountStore>,
}

impl std::fmt::Debug for Stores {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stores")
            .field("kv", &self.kv)
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

impl Stores {
    /// Connect to the infrastructure's Valkey, reading the wall clock.
    ///
    /// # Errors
    /// [`BusError::Unreached`] when the server cannot be reached.
    pub async fn connect(infra: &InfraConfig) -> Result<Self, BusError> {
        Ok(Self::on(Kv::connect(&infra.valkey_url).await?, Clock::Wall))
    }

    /// Every store on one Valkey connection, reading the time by `clock`.
    pub fn on(kv: Kv, clock: Clock) -> Self {
        Self {
            clock,
            registry: Arc::new(ValkeyRegistryStore::new(kv.clone())),
            seeds: Arc::new(ValkeySeedStore::new(kv.clone())),
            sessions: Arc::new(ValkeySessionStore::new(kv.clone())),
            resources: Arc::new(ValkeyResourceHeadStore::new(kv.clone())),
            templates: Arc::new(ValkeyTemplateStore::new(kv.clone())),
            learning: Arc::new(ValkeyLearningStore::new(kv.clone())),
            element_traces: Arc::new(ValkeyElementTraceStore::new(kv.clone())),
            proxies: Arc::new(ValkeyProxyStore::new(kv.clone())),
            leases: Arc::new(ValkeyLeaseStore::new(kv.clone())),
            minute_counts: Arc::new(ValkeyMinuteCountStore::new(kv.clone())),
            kv,
        }
    }

    /// The clock the process reads the time by.
    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// Where the registrations are kept.
    pub fn registry(&self) -> Arc<dyn RegistryStore> {
        self.registry.clone()
    }

    /// Where seed data is stored.
    pub fn seeds(&self) -> Arc<dyn SeedStore> {
        self.seeds.clone()
    }

    /// Where the pool's sessions and the sites' measured lifetimes are kept.
    pub fn sessions(&self) -> Arc<dyn SessionStore> {
        self.sessions.clone()
    }

    /// Where the stored resources' heads and their bodies' markers are kept.
    pub fn resources(&self) -> Arc<dyn ResourceHeadStore> {
        self.resources.clone()
    }

    /// Where the origins' templates are stored.
    pub fn templates(&self) -> Arc<dyn TemplateStore> {
        self.templates.clone()
    }

    /// Where the learned rows are kept.
    pub fn learning(&self) -> Arc<dyn LearningStore> {
        self.learning.clone()
    }

    /// Where what the sites keep of the elements selectors found is kept.
    pub fn element_traces(&self) -> Arc<dyn ElementTraceStore> {
        self.element_traces.clone()
    }

    /// Where the proxy pool's state is kept.
    pub fn proxies(&self) -> Arc<dyn ProxyStore> {
        self.proxies.clone()
    }

    /// Where leases are kept.
    pub fn leases(&self) -> Arc<dyn LeaseStore> {
        self.leases.clone()
    }

    /// Where the counts by minute are kept.
    pub fn minute_counts(&self) -> Arc<dyn MinuteCountStore> {
        self.minute_counts.clone()
    }

    /// The timetable `name` (open: each user names its own).
    pub fn timetable(&self, name: &str) -> Arc<dyn TimetableStore> {
        Arc::new(ValkeyTimetableStore::new(self.kv.clone(), name))
    }

    /// Task management: everything the services do with a task.
    pub fn tasks(&self) -> Tasks {
        Tasks::new(Arc::new(ValkeyTaskStore::new(self.kv.clone())), self.clock)
    }
}
