//! Proxy seed routes: the worker reads and writes the proxy store directly
//! ([`nr_shared::proxy_pool::ProxyStore`]).

use std::sync::Arc;

use nr_shared::api::Page;
use nr_shared::mask::mask_url;
use nr_shared::model::{GroupKey, ProxySeed, is_valid_seed_id};
use nr_shared::proxy_pool::{ProxyState, ProxyStatus, ProxyStore};
use nr_shared::time::Clock;

use nr_shared::http::ApiError;

#[derive(Clone)]
pub(crate) struct ProxyService {
    store: Arc<dyn ProxyStore>,
    /// What the marks' ends are read by.
    clock: Clock,
}

impl ProxyService {
    pub(crate) fn new(store: Arc<dyn ProxyStore>, clock: Clock) -> Self {
        Self { store, clock }
    }

    /// The page of at most `size` seeds after the seed `after`, in the order of their ids (the
    /// store lists them so), each with the marks on it now.
    pub(crate) async fn list(
        &self,
        after: Option<&str>,
        size: u32,
    ) -> Result<Page<ProxyStatus>, ApiError> {
        let mut states = self.store.list().await?;
        states.retain(|state| after.is_none_or(|after| state.seed.id.as_str() > after));
        // One more than the page holds tells whether a page follows.
        let more = states.len() > size as usize;
        states.truncate(size as usize);
        let next = states
            .last()
            .filter(|_| more)
            .map(|state| state.seed.id.clone());
        Ok(Page {
            items: self.statuses(states).await?,
            next,
        })
    }

    pub(crate) async fn get(&self, id: &str) -> Result<ProxyStatus, ApiError> {
        check_id(id)?;
        let state = self.store.get(id).await?.ok_or_else(no_such_seed)?;
        let mut statuses = self.statuses(vec![state]).await?;
        Ok(statuses.remove(0))
    }

    /// Store `seed`, or redefine the seed of its id.
    pub(crate) async fn create(&self, seed: ProxySeed) -> Result<ProxyState, ApiError> {
        seed.validate()
            .map_err(|msg| ApiError::bad_request("invalid_proxy", msg))?;
        let state = match self.store.get(&seed.id).await? {
            Some(before) => before.redefined(seed),
            None => ProxyState::new(seed),
        };
        self.store.put(&state).await?;
        Ok(masked(state))
    }

    pub(crate) async fn delete(&self, id: &str) -> Result<(), ApiError> {
        check_id(id)?;
        if self.store.delete(id).await? {
            Ok(())
        } else {
            Err(no_such_seed())
        }
    }

    /// The seeds with the marks on them, read for all at once, masked.
    async fn statuses(&self, states: Vec<ProxyState>) -> Result<Vec<ProxyStatus>, ApiError> {
        let groups: Vec<GroupKey> = states.iter().map(|s| s.seed.group_key()).collect();
        let seeds: Vec<(&str, &GroupKey)> = states
            .iter()
            .zip(&groups)
            .map(|(s, g)| (s.seed.id.as_str(), g))
            .collect();
        let marks = self
            .store
            .marks_of_seeds(&seeds, self.clock.now_ms())
            .await?;
        Ok(states
            .into_iter()
            .zip(marks)
            .map(|(state, marks)| ProxyStatus {
                state: masked(state),
                marks,
            })
            .collect())
    }
}

/// The seed without the credentials in its URL.
fn masked(mut state: ProxyState) -> ProxyState {
    state.seed.url = state.seed.url.as_deref().map(mask_url);
    state
}

fn no_such_seed() -> ApiError {
    ApiError::not_found("no such proxy seed")
}

/// A seed's id as a path names it.
fn check_id(id: &str) -> Result<(), ApiError> {
    if is_valid_seed_id(id) {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "invalid_proxy_id",
            "proxy id must be 1-128 of letters, digits, '-', '_', '.', not only dots",
        ))
    }
}
