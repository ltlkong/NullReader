//! The learned rows' store in memory ([`nr_shared::learning`]).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::bus::{BusError, Hear, Heard};
use nr_shared::learning::{Changed, Counted, LearningStore, Level, Of, VENDOR_FIELD, levels};

const DAY_MS: u64 = 86_400_000;

/// The learned rows in process memory, for tests.
#[derive(Default)]
pub struct MemoryLearningStore {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    levels: HashMap<Of, HashMap<String, String>>,
    followers: Vec<Hear<Changed>>,
}

impl std::fmt::Debug for MemoryLearningStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryLearningStore")
            .finish_non_exhaustive()
    }
}

impl MemoryLearningStore {
    /// Add what one step counted, at `now_ms`, as the Valkey store's count does.
    pub fn count(&self, counted: &Counted, now_ms: u64) {
        let day = now_ms / DAY_MS;
        let mut state = self.state.lock().unwrap();
        let mut said = Vec::new();
        if let Some(vendor) = &counted.vendor {
            let of = Of::VendorOf(counted.site.origin.clone());
            state
                .levels
                .entry(of.clone())
                .or_default()
                .insert(VENDOR_FIELD.to_string(), vendor.clone());
            said.push(Changed {
                of,
                field: VENDOR_FIELD.to_string(),
                value: vendor.clone(),
            });
        }
        for (of, rows) in levels(counted) {
            for (row, counts) in rows {
                for (counter, by) in counts.counted() {
                    let field = format!("{} {day} {}", row.stored(), counter.as_str());
                    let by = by.round() as i64;
                    let fields = state.levels.entry(of.clone()).or_default();
                    let was: i64 = fields.get(&field).map_or(0, |v| v.parse().unwrap());
                    fields.insert(field.clone(), (was + by).to_string());
                    said.push(Changed {
                        of: of.clone(),
                        field,
                        value: by.to_string(),
                    });
                }
            }
        }
        for change in said {
            for hear in &mut state.followers {
                hear(Heard::Change(change.clone()));
            }
        }
    }
}

#[async_trait]
impl LearningStore for MemoryLearningStore {
    async fn read(&self, of: &[Of]) -> Result<Vec<Level>, BusError> {
        let state = self.state.lock().unwrap();
        of.iter()
            .map(|of| {
                let fields = state.levels.get(of).cloned().unwrap_or_default();
                Level::read(fields).map_err(|what| BusError::Decode {
                    key: format!("{of:?}"),
                    what,
                    source: None,
                })
            })
            .collect()
    }

    fn follow(&self, _shutdown: CancellationToken, mut hear: Hear<Changed>) {
        hear(Heard::Subscribed);
        self.state.lock().unwrap().followers.push(hear);
    }
}
