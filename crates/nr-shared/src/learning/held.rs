//! The learned rows as a reader holds them, kept by what every count publishes.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::{Changed, Learned, LearningStore, Level, Of};
use crate::held::{self, Follow, Held};
use crate::model::{Country, SiteKeys};
use crate::stores::BusError;
use crate::time::{Clock, day_of};

/// The learned rows as a reader holds them.
#[derive(Clone)]
pub struct HeldLearning {
    store: Arc<dyn LearningStore>,
    held: Arc<Held<Of, Arc<Level>>>,
    clock: Clock,
}

impl std::fmt::Debug for HeldLearning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldLearning")
            .field("held", &self.held)
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

impl HeldLearning {
    /// Holding the learned rows in `bytes`; the day is read by `clock`.
    pub fn new(store: Arc<dyn LearningStore>, clock: Clock, bytes: u64) -> Self {
        Self {
            store,
            held: Arc::new(Held::new(bytes)),
            clock,
        }
    }

    /// Hold what is read, kept by the counts heard, until `shutdown` ([`held::follow`]).
    pub async fn follow(&self, shutdown: CancellationToken) {
        let store = self.store.clone();
        let token = shutdown.clone();
        held::follow(
            self.clone(),
            move |hear| store.follow(token, hear),
            shutdown,
        )
        .await;
    }

    /// What was learned of `site` for a task of `country`, weighed as of today.
    ///
    /// # Errors
    /// [`BusError`] when a level not held cannot be read from the store, or one read does not
    /// decode.
    pub async fn learned(
        &self,
        country: Option<Country>,
        site: &SiteKeys,
    ) -> Result<Learned, BusError> {
        let country = country.map_or_else(String::new, Country::key);
        let at = |key: &str| Of::Site {
            country: country.clone(),
            key: key.to_string(),
        };
        let mut levels = vec![
            at(&site.origin),
            Of::Everywhere {
                country: country.clone(),
            },
            Of::VendorOf(site.origin.clone()),
        ];
        levels.extend(site.template.as_deref().map(at));
        let held = self.read(&levels).await?;
        let vendor = match &held[2].vendor {
            Some(vendor) => Some(self.read(&[Of::Vendor(vendor.clone())]).await?.remove(0)),
            None => None,
        };
        let today = day_of(self.clock.now_ms());
        Ok(Learned {
            template: held.get(3).map_or_default(|f| f.weighed(today)),
            site: held[0].weighed(today),
            vendor: vendor.map_or_default(|f| f.weighed(today)),
            everywhere: held[1].weighed(today),
        })
    }

    async fn read(&self, levels: &[Of]) -> Result<Vec<Arc<Level>>, BusError> {
        self.held
            .get_or_read_all(levels, |missing| async move {
                let read = self.store.read(&missing).await?;
                Ok(read.into_iter().map(Arc::new).collect())
            })
            .await
    }
}

/// The learned rows as held, kept by the counts heard.
impl Follow for HeldLearning {
    type Change = Changed;

    async fn read(&self) -> Result<(), BusError> {
        self.held.read_afresh();
        Ok(())
    }

    /// A change whose value does not apply to the level held is an error said with the level.
    fn apply(&self, changed: Changed) {
        let Changed { of, field, value } = changed;
        let mut undecoded = None;
        self.held.change(&of, |level| {
            undecoded = Arc::make_mut(level).heard(&field, &value).err();
        });
        if let Some(what) = undecoded {
            tracing::error!(level = ?of, %what, "a learning change does not decode; the level is read again");
            self.held.forget(&of);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/learning/held.rs"]
mod tests;
