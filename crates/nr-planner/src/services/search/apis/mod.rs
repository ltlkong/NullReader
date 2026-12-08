//! Third-party search APIs: the interface one implements ([`SearchApi`]) and the registry of those
//! a deployment has ([`SearchApis`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use nr_shared::model::Country;
use serde::{Deserialize, Serialize};

/// A result a search lists: its address, its title and its snippet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Hit {
    pub url: String,
    pub title: String,
    pub snippet: String,
}

/// A search API: asked a query in a country, it answers at most `limit` results, best first.
#[async_trait]
pub(crate) trait SearchApi: Send + Sync {
    /// The name a request's `engine` names it by.
    fn name(&self) -> &str;

    /// The results of `query` in `country` (an ISO 3166-1 alpha-2 code, upper case), at most
    /// `limit`.
    async fn search(
        &self,
        query: &str,
        country: Country,
        limit: u32,
    ) -> Result<Vec<Hit>, SearchApiError>;
}

/// Why a search API gave no results: in words, with its cause.
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub(crate) struct SearchApiError {
    what: String,
    #[source]
    source: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl SearchApiError {
    /// `what` went wrong, caused by `source` when given.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no search API is built yet: what one will fail with"
        )
    )]
    pub(crate) fn new(
        what: impl Into<String>,
        source: Option<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        Self {
            what: what.into(),
            source,
        }
    }
}

/// The search APIs a deployment has, by name.
#[derive(Clone, Default)]
pub(crate) struct SearchApis(Arc<BTreeMap<String, Arc<dyn SearchApi>>>);

impl std::fmt::Debug for SearchApis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

impl SearchApis {
    /// The registry of `apis`, each by its name.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no search API is built yet: the app registers none"
        )
    )]
    pub(crate) fn new(apis: impl IntoIterator<Item = Arc<dyn SearchApi>>) -> Self {
        Self(Arc::new(
            apis.into_iter()
                .map(|api| (api.name().to_owned(), api))
                .collect(),
        ))
    }

    /// The API named `name`.
    pub(crate) fn get(&self, name: &str) -> Option<&Arc<dyn SearchApi>> {
        self.0.get(name)
    }

    /// Their names, in order.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}
