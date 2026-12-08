//! The learned rows' store in memory ([`nr_shared::learning`]).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::learning::{
    Changed, Counted, Counts, LearningStore, Level, Of, Row, VENDOR_FIELD, at_vendor, levels,
};
use nr_shared::stores::{BusError, Hear, Heard};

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
    /// Add what one step counted, at `now_ms`, as the Valkey store's count does: at its levels,
    /// and at its site's vendor, the one its page named, else the one its origin last had.
    pub fn count(&self, counted: &Counted, now_ms: u64) {
        let day = now_ms / DAY_MS;
        let mut state = self.state.lock().unwrap();
        let mut said = Vec::new();
        let of = Of::VendorOf(counted.site.origin.clone());
        let vendor = if let Some(vendor) = &counted.vendor {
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
            Some(vendor.clone())
        } else {
            state
                .levels
                .get(&of)
                .and_then(|fields| fields.get(VENDOR_FIELD))
                .cloned()
        };
        let mut counts = levels(counted);
        if let Some(vendor) = vendor {
            counts.push((Of::Vendor(vendor), at_vendor(counted)));
        }
        for (of, rows) in counts {
            state.add(&of, &rows, day, &mut said);
        }
        for change in said {
            for hear in &mut state.followers {
                hear(Heard::Change(change.clone()));
            }
        }
    }
}

impl State {
    /// Add `rows` to the level `of` on `day`, saying each field's total in `said`.
    fn add(&mut self, of: &Of, rows: &[&(Row, Counts)], day: u64, said: &mut Vec<Changed>) {
        for (row, counts) in rows {
            for (counter, by) in counts.counted() {
                let field = format!("{} {day} {}", row.stored(), counter.as_str());
                let by = by.round() as i64;
                let fields = self.levels.entry(of.clone()).or_default();
                let was: i64 = fields.get(&field).map_or(0, |v| v.parse().unwrap());
                let total = (was + by).to_string();
                fields.insert(field.clone(), total.clone());
                said.push(Changed {
                    of: of.clone(),
                    field,
                    value: total,
                });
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
