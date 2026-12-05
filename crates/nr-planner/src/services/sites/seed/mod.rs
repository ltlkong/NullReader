//! The planner's seed: its site actions as a kind of seed data (`kind`, [`PlannerSeed`]; its sets
//! are `worker.seeds.planner`, each holding `sites.yaml`, a list).

mod kind;

pub(crate) use kind::PlannerSeed;
