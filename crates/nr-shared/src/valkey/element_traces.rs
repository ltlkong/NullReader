//! [`ElementTraceStore`] on Valkey (the key: [`keys::element_traces`]).

use async_trait::async_trait;

use super::conn::Kv;
use super::keys;
use crate::element_traces::{
    ElementTrace, ElementTraceStore, KeptElement, KeptTrace, LearnedElement, Presence,
};
use crate::stores::BusError;

/// The fields of a selector at a place, in this order: its trace, then its presence flags.
const PARTS: [&str; 3] = ["trace", "missed", "optional"];

/// A selector's field at a place.
fn field(place: &str, selector: &str, part: &str) -> String {
    format!("{place} {selector} {part}")
}

/// The origins' element traces in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyElementTraceStore {
    kv: Kv,
}

impl ValkeyElementTraceStore {
    /// The origins' element traces on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

#[async_trait]
impl ElementTraceStore for ValkeyElementTraceStore {
    async fn read(
        &self,
        origin: &str,
        places: &[String],
        selectors: &[String],
    ) -> Result<Vec<KeptElement>, BusError> {
        if places.is_empty() || selectors.is_empty() {
            return Ok(vec![KeptElement::default(); selectors.len()]);
        }
        let key = keys::element_traces(origin);
        let fields: Vec<String> = selectors
            .iter()
            .flat_map(|selector| {
                places.iter().flat_map(move |place| {
                    PARTS.iter().map(move |part| field(place, selector, part))
                })
            })
            .collect();
        let traces: Vec<&String> = fields.iter().step_by(PARTS.len()).collect();
        let (values, until): (Vec<Option<String>>, Vec<i64>) = redis::pipe()
            .atomic()
            .cmd("HMGET")
            .arg(&key)
            .arg(&fields)
            .cmd("HPEXPIRETIME")
            .arg(&key)
            .arg("FIELDS")
            .arg(traces.len())
            .arg(&traces)
            .query_async(&mut self.kv.conn())
            .await?;
        (0..selectors.len())
            .map(|at| {
                for place in 0..places.len() {
                    let traced = at * places.len() + place;
                    let from = traced * PARTS.len();
                    let (trace, missed, optional) =
                        (&values[from], &values[from + 1], &values[from + 2]);
                    if trace.is_none() && missed.is_none() && optional.is_none() {
                        continue;
                    }
                    let trace = match trace {
                        Some(json) => Some(KeptTrace {
                            trace: serde_json::from_str::<ElementTrace>(json).map_err(|err| {
                                BusError::Decode {
                                    key: format!("{key} {}", fields[from]),
                                    what: "not an element trace".into(),
                                    source: Some(err.into()),
                                }
                            })?,
                            // Every trace is written with when it is forgotten.
                            forgotten_at_ms: u64::try_from(until[traced]).map_err(|_| {
                                BusError::Decode {
                                    key: format!("{key} {}", fields[from]),
                                    what: format!(
                                        "the trace has no time it is forgotten at ({})",
                                        until[traced]
                                    ),
                                    source: None,
                                }
                            })?,
                        }),
                        None => None,
                    };
                    let presence = if optional.is_some() {
                        Some(Presence::Optional)
                    } else {
                        missed.as_ref().map(|_| Presence::Missed)
                    };
                    return Ok(KeptElement {
                        trace,
                        presence,
                        place,
                    });
                }
                Ok(KeptElement::default())
            })
            .collect()
    }

    async fn keep(
        &self,
        origin: &str,
        place: &str,
        learned: &[LearnedElement],
        forgotten_at_ms: u64,
    ) -> Result<(), BusError> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for one in learned {
            if let Some(trace) = &one.trace {
                pairs.push((
                    field(place, &one.selector, "trace"),
                    serde_json::to_string(trace)?,
                ));
            }
            if let Some(presence) = one.presence {
                pairs.push((field(place, &one.selector, presence.as_str()), "1".into()));
            }
        }
        if pairs.is_empty() {
            return Ok(());
        }
        let _: i64 = redis::cmd("HSETEX")
            .arg(keys::element_traces(origin))
            .arg("PXAT")
            .arg(forgotten_at_ms)
            .arg("FIELDS")
            .arg(pairs.len())
            .arg(&pairs)
            .query_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/live/valkey/element_traces.rs"]
mod live;
