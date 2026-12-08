//! [`ElementTraceStore`] in process memory, for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use nr_shared::element_traces::{
    ElementTrace, ElementTraceStore, KeptElement, KeptTrace, LearnedElement, Presence,
};
use nr_shared::stores::BusError;
use nr_shared::time::Clock;

/// The origins' element traces in memory, forgotten by `clock`.
pub struct MemoryElementTraceStore {
    clock: Clock,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// By origin and field: the value, and when it is forgotten.
    fields: HashMap<(String, String), (Field, u64)>,
    /// Fields written, in all.
    written: usize,
}

#[derive(Clone)]
enum Field {
    Trace(Box<ElementTrace>),
    Flag,
}

impl std::fmt::Debug for MemoryElementTraceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryElementTraceStore")
            .finish_non_exhaustive()
    }
}

impl MemoryElementTraceStore {
    /// Nothing kept; what is kept is forgotten at its time by `clock`.
    pub fn new(clock: Clock) -> Self {
        Self {
            clock,
            state: Mutex::default(),
        }
    }

    /// How many fields were written in all.
    pub fn written(&self) -> usize {
        self.state.lock().expect("state lock").written
    }
}

/// A selector's field at a place, as the Valkey store names it.
fn field(place: &str, selector: &str, part: &str) -> String {
    format!("{place} {selector} {part}")
}

#[async_trait]
impl ElementTraceStore for MemoryElementTraceStore {
    async fn read(
        &self,
        origin: &str,
        places: &[String],
        selectors: &[String],
    ) -> Result<Vec<KeptElement>, BusError> {
        let now = self.clock.now_ms();
        let state = self.state.lock().expect("state lock");
        let get = |name: String| {
            state
                .fields
                .get(&(origin.to_string(), name))
                .filter(|(_, until)| *until > now)
                .cloned()
        };
        Ok(selectors
            .iter()
            .map(|selector| {
                places
                    .iter()
                    .enumerate()
                    .find_map(|(at, place)| {
                        let trace = get(field(place, selector, "trace"));
                        let missed = get(field(place, selector, Presence::Missed.as_str()));
                        let optional = get(field(place, selector, Presence::Optional.as_str()));
                        if trace.is_none() && missed.is_none() && optional.is_none() {
                            return None;
                        }
                        Some(KeptElement {
                            trace: trace.and_then(|(value, forgotten_at_ms)| match value {
                                Field::Trace(trace) => Some(KeptTrace {
                                    trace: *trace,
                                    forgotten_at_ms,
                                }),
                                Field::Flag => None,
                            }),
                            presence: if optional.is_some() {
                                Some(Presence::Optional)
                            } else {
                                missed.map(|_| Presence::Missed)
                            },
                            place: at,
                        })
                    })
                    .unwrap_or_default()
            })
            .collect())
    }

    async fn keep(
        &self,
        origin: &str,
        place: &str,
        learned: &[LearnedElement],
        forgotten_at_ms: u64,
    ) -> Result<(), BusError> {
        let mut state = self.state.lock().expect("state lock");
        for one in learned {
            if let Some(trace) = &one.trace {
                let name = field(place, &one.selector, "trace");
                state.fields.insert(
                    (origin.to_string(), name),
                    (Field::Trace(Box::new(trace.clone())), forgotten_at_ms),
                );
                state.written += 1;
            }
            if let Some(presence) = one.presence {
                let name = field(place, &one.selector, presence.as_str());
                state
                    .fields
                    .insert((origin.to_string(), name), (Field::Flag, forgotten_at_ms));
                state.written += 1;
            }
        }
        Ok(())
    }
}
