//! The planner's seed: its site actions as a kind of seed data ([`PlannerSeed`]; its sets are
//! `worker.seeds.planner`, each holding `sites.yaml`, a list).

use nr_shared::seed::{NamedSet, SeedKind};

use super::{Sites, Written};

/// The file a set holds.
const DOCUMENT: &str = "sites.yaml";

/// The planner's seed: its site actions.
#[derive(Debug)]
pub(crate) struct PlannerSeed;

impl SeedKind for PlannerSeed {
    const NAME: &'static str = "planner";
    const DOCUMENTS: &'static [&'static str] = &[DOCUMENT];
    type Merged = Vec<Written>;
    type Held = Sites;

    fn merge(sets: &[NamedSet]) -> Result<Vec<Written>, String> {
        let mut all = Vec::new();
        for set in sets {
            all.extend(set.list::<Written>(DOCUMENT)?);
        }
        Ok(all)
    }

    fn compile(written: Vec<Written>) -> Result<Sites, String> {
        Sites::new(written)
    }
}
