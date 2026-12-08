//! [`TemplateStore`] in process memory, for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::stores::{BusError, Hear, Heard};
use nr_shared::templates::{OriginTemplates, StoredTemplate, TemplateChange, TemplateStore};

/// The origins' templates in memory, with the store's followers.
#[derive(Default)]
pub struct MemoryTemplateStore {
    state: Mutex<State>,
}

impl std::fmt::Debug for MemoryTemplateStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryTemplateStore")
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct State {
    origins: HashMap<String, OriginTemplates>,
    followers: Vec<Hear<TemplateChange>>,
    reads: usize,
}

impl MemoryTemplateStore {
    /// The origin's templates and their version are forgotten.
    pub fn forget(&self, origin: &str) {
        self.lock().origins.remove(origin);
    }

    /// How many times it was read.
    pub fn reads(&self) -> usize {
        self.lock().reads
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("state lock")
    }
}

#[async_trait]
impl TemplateStore for MemoryTemplateStore {
    async fn read(&self, origin: &str) -> Result<OriginTemplates, BusError> {
        let mut state = self.lock();
        state.reads += 1;
        Ok(state.origins.get(origin).cloned().unwrap_or_default())
    }

    async fn write(
        &self,
        origin: &str,
        version: u64,
        template: &StoredTemplate,
    ) -> Result<bool, BusError> {
        let mut state = self.lock();
        let templates = state.origins.entry(origin.to_string()).or_default();
        if templates.version != version {
            return Ok(false);
        }
        templates.apply(version + 1, template);
        let change = TemplateChange {
            origin: origin.to_string(),
            version: version + 1,
            template: template.clone(),
        };
        for hear in &mut state.followers {
            hear(Heard::Change(change.clone()));
        }
        Ok(true)
    }

    fn follow(&self, _shutdown: CancellationToken, mut hear: Hear<TemplateChange>) {
        hear(Heard::Subscribed);
        self.lock().followers.push(hear);
    }
}

#[cfg(test)]
#[path = "../../unit/templates/memory.rs"]
mod tests;
